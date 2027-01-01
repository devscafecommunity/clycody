//! The same steps on each kind of database. SQLite always; the servers with
//! `CLYCODY_TEST_DB="mysql://root:x@127.0.0.1:3306/t postgres://…"` and
//! `cargo test -p clycody-db -- --ignored`. They make and drop a table.

use clycody_db::{Cell, Db, Engine, Error, MAX_ROWS, Outcome, PAGE, Table, Target};

fn text(s: &str) -> Cell {
    Cell::Text(s.into())
}

fn steps(target: &Target, password: Option<&str>) {
    let mut db = Db::connect(target, password).unwrap();
    db.query("", "DROP TABLE IF EXISTS clycody_t").unwrap();
    let odd = if target.engine == Engine::MySql {
        "`o dd`"
    } else {
        "\"o dd\""
    };
    let make = format!("CREATE TABLE clycody_t (id INT PRIMARY KEY, {odd} VARCHAR(50), n INT)");
    assert!(matches!(db.query("", &make).unwrap(), Outcome::Changed(_)));
    for from in (0..1100).step_by(100) {
        let rows: Vec<String> = (from..from + 100)
            .map(|i| format!("({i}, 'r{i}', NULL)"))
            .collect();
        let sql = format!("INSERT INTO clycody_t VALUES {}", rows.join(","));
        assert_eq!(db.query("", &sql).unwrap(), Outcome::Changed(100));
    }
    let find = |db: &mut Db| {
        let all = db.catalog().unwrap().tables;
        all.into_iter().find(|t| t.name == "clycody_t").unwrap()
    };
    let t: Table = find(&mut db);
    assert!(!t.view);

    let g = db.rows(&t, 0).unwrap();
    assert_eq!(g.columns, ["id", "o dd", "n"]);
    assert_eq!(
        (g.rows.len(), g.more, g.key.as_slice()),
        (PAGE, true, &[0][..])
    );
    assert_eq!(g.rows[3], [text("3"), text("r3"), Cell::Null]);
    let g = db.rows(&t, 1000).unwrap();
    assert_eq!((g.rows.len(), g.more), (100, false));

    let key = |v: &str| vec![("id".to_string(), v.to_string())];
    let nasty = "it's \\ \"q\" `b` çã 😀; DROP TABLE clycody_t; --";
    db.update(&t, &key("3"), "o dd", Some(nasty)).unwrap();
    db.update(&t, &key("3"), "n", Some("42")).unwrap();
    db.update(&t, &key("3"), "n", Some("42")).unwrap();
    assert_eq!(
        db.rows(&t, 0).unwrap().rows[3],
        [text("3"), text(nasty), text("42")]
    );
    db.update(&t, &key("3"), "o dd", None).unwrap();
    db.delete(&t, &key("4")).unwrap();
    assert!(db.delete(&t, &key("4")).is_err(), "gone already");
    assert!(db.delete(&t, &[]).is_err(), "never every row");
    assert_eq!(db.rows(&t, 0).unwrap().rows[4][0], text("5"));

    let Outcome::Rows(g) = db
        .query("", "SELECT * FROM clycody_t ORDER BY id;")
        .unwrap()
    else {
        panic!("expected rows");
    };
    assert_eq!((g.rows.len(), g.more), (MAX_ROWS, true));
    assert!(g.key.is_empty());
    assert!(matches!(db.query("", "SELEC 1"), Err(Error::Other(_))));
    assert!(db.query("", "SELECT nope FROM clycody_t").is_err());
    // It goes on working after an error.
    assert!(db.query("", "SELECT 1").is_ok());
    db.query("", "DROP TABLE clycody_t").unwrap();
}

/// A new, empty schema is listed, and queries can run inside it.
fn empty_schema(target: &Target, password: Option<&str>) {
    let mut db = Db::connect(target, password).unwrap();
    db.query("", "DROP SCHEMA IF EXISTS clycody_empty").unwrap();
    db.query("", "CREATE SCHEMA clycody_empty").unwrap();
    let all = db.catalog().unwrap();
    assert!(all.schemas.iter().any(|s| s == "clycody_empty"));
    assert!(
        !all.schemas
            .iter()
            .any(|s| s == "information_schema" || s == "pg_catalog")
    );
    assert!(!all.tables.iter().any(|t| t.schema == "clycody_empty"));
    if target.engine == Engine::MySql {
        db.query("clycody_empty", "CREATE TABLE inside (a INT)")
            .unwrap();
        let all = db.catalog().unwrap().tables;
        let t = all.iter().find(|t| t.name == "inside").unwrap();
        assert_eq!(t.schema, "clycody_empty");
    }
    db.query("", "DROP SCHEMA clycody_empty").unwrap();
}

#[test]
fn sqlite() {
    let path = std::env::temp_dir().join(format!("clycody-db-{}.db", std::process::id()));
    std::fs::write(&path, "").unwrap();
    let (target, _) = Target::parse(path.to_str().unwrap(), &path).unwrap();
    steps(&target, None);
    std::fs::remove_file(&path).unwrap();
    assert!(
        Db::connect(&target, None).is_err() && !path.exists(),
        "never makes a file"
    );
}

#[test]
#[ignore = "needs the servers in CLYCODY_TEST_DB"]
fn servers() {
    let all = std::env::var("CLYCODY_TEST_DB").unwrap_or_default();
    for address in all.split_whitespace() {
        let (target, password) = Target::parse(address, "/".as_ref()).unwrap();
        for wrong in [None, Some("wrong")] {
            let e = Db::connect(&target, wrong).unwrap_err();
            assert!(matches!(e, Error::Password(_)), "{e:?}");
        }
        steps(&target, password.as_deref());
        empty_schema(&target, password.as_deref());
        println!("{target}: ok");
    }
}
