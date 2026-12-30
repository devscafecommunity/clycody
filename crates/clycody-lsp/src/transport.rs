//! `Content-Length` framed JSON-RPC messages.

use std::io;

use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Largest message accepted (guards against a broken header).
pub const MAX_MESSAGE: usize = 64 * 1024 * 1024;

/// Reads one message; `Ok(None)` on clean EOF.
pub async fn read_message<R: AsyncBufRead + Unpin>(r: &mut R) -> io::Result<Option<Value>> {
    let mut len = None;
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line).await? == 0 {
            return if len.is_none() {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
        let l = line.trim_end();
        if l.is_empty() {
            if len.is_some() {
                break;
            }
            continue;
        }
        if let Some((k, v)) = l.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                let n: usize = v
                    .trim()
                    .parse()
                    .map_err(|_| invalid("bad Content-Length"))?;
                if n > MAX_MESSAGE {
                    return Err(invalid("message too large"));
                }
                len = Some(n);
            }
        }
    }
    let mut body = vec![0; len.unwrap_or(0)];
    r.read_exact(&mut body).await?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|e| invalid(&e.to_string()))
}

/// Writes one message and flushes.
pub async fn write_message<W: AsyncWrite + Unpin>(w: &mut W, msg: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(msg)?;
    w.write_all(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes())
        .await?;
    w.write_all(&body).await?;
    w.flush().await
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::BufReader;

    #[tokio::test]
    async fn roundtrip_and_errors() {
        let mut buf = Vec::new();
        write_message(&mut buf, &json!({"a": 1})).await.unwrap();
        write_message(&mut buf, &json!({"b": "é"})).await.unwrap();
        let mut r = BufReader::new(&buf[..]);
        assert_eq!(read_message(&mut r).await.unwrap(), Some(json!({"a": 1})));
        assert_eq!(read_message(&mut r).await.unwrap(), Some(json!({"b": "é"})));
        assert_eq!(read_message(&mut r).await.unwrap(), None);

        let extra = b"Content-Type: x\r\ncontent-length: 2\r\n\r\n{}";
        assert_eq!(
            read_message(&mut BufReader::new(&extra[..])).await.unwrap(),
            Some(json!({}))
        );
        let bad = b"Content-Length: x\r\n\r\n";
        assert!(read_message(&mut BufReader::new(&bad[..])).await.is_err());
        let huge = format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE + 1);
        assert!(
            read_message(&mut BufReader::new(huge.as_bytes()))
                .await
                .is_err()
        );
        let truncated = b"Content-Length: 10\r\n\r\n{}";
        assert!(
            read_message(&mut BufReader::new(&truncated[..]))
                .await
                .is_err()
        );
        let eof_in_header = b"Content-Length: 2\r\n";
        assert!(
            read_message(&mut BufReader::new(&eof_in_header[..]))
                .await
                .is_err()
        );
        let not_json = b"Content-Length: 2\r\n\r\nxx";
        assert!(
            read_message(&mut BufReader::new(&not_json[..]))
                .await
                .is_err()
        );
    }
}
