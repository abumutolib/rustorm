// Included by parity_sync.rs and parity_async.rs: `w!` waits for a result the
// way each provider does, so both run exactly the same assertions.

use rustorm::sql::escape_like;
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(feature = "time")]
use time::{Date, Duration as Span, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Entity)]
#[table("users")]
struct User {
    #[auto_increment]
    id: i32,
    name: String,
    age: Option<i32>,
}

fn user(name: &str, age: Option<i32>) -> User {
    User { id: 0, name: name.into(), age }
}

#[derive(Debug, Clone, PartialEq, Entity)]
#[table("notes")]
#[soft_delete]
struct Note {
    #[primary_key]
    id: Uuid,
    #[foreign_key("users", "id")]
    owner: Option<i32>,
    #[foreign_key("notes", "id")]
    parent: Option<Uuid>,
    title: String,
    is_deleted: bool,
}

fn note(title: &str, owner: Option<i32>, parent: Option<Uuid>) -> Note {
    Note { id: Uuid::new_v4(), owner, parent, title: title.into(), is_deleted: false }
}

#[derive(Debug, Clone, PartialEq, Entity)]
#[table("docs")]
struct Doc {
    #[auto_increment]
    id: i64,
    body: String,
    #[row_version]
    version: i32,
}

#[derive(Debug, Clone, PartialEq, Entity)]
#[table("Reserved.order")]
struct Reserved {
    #[primary_key]
    #[column("\"Select\"")]
    select: i32,
    #[column("\"mixed Case\"")]
    group: String,
    #[not_mapped]
    note: u8,
}

#[derive(Debug, Clone, PartialEq, Entity)]
#[table("everything")]
struct Everything {
    #[auto_increment]
    id: i16,
    small: i16,
    int: i32,
    big: i64,
    real: f32,
    double: f64,
    flag: bool,
    text: String,
    uuid: Uuid,
    #[cfg(feature = "chrono")]
    chrono_ts: chrono::NaiveDateTime,
    #[cfg(feature = "chrono")]
    chrono_tstz: chrono::DateTime<chrono::Utc>,
    #[cfg(feature = "chrono")]
    chrono_date: chrono::NaiveDate,
    #[cfg(feature = "chrono")]
    chrono_time: chrono::NaiveTime,
    #[cfg(feature = "chrono")]
    chrono_maybe: Option<chrono::DateTime<chrono::Utc>>,
    bytes: Vec<u8>,
    tags: Vec<String>,
    maybe_uuid: Option<Uuid>,
    maybe_bytes: Option<Vec<u8>>,
    #[cfg(feature = "json")]
    json: serde_json::Value,
    #[cfg(feature = "decimal")]
    #[sql_type("NUMERIC(12,2)")]
    amount: rustorm_decimal::Decimal,
}
#[cfg(feature = "decimal")]
use rust_decimal as rustorm_decimal;

fn names(users: &[User]) -> Vec<&str> {
    users.iter().map(|u| u.name.as_str()).collect()
}

scenario!(crud_and_generated_values, |_test, db| {
    w!(db.ensure_created(&[User::table_def()])).unwrap();
    let ann = w!(db.set::<User>().add_returning(&user("ann", Some(30)))).unwrap();
    assert_eq!((ann.id, ann.name.as_str()), (1, "ann"));
    assert_eq!(w!(db.set::<User>().add(&user("bob", None))).unwrap(), 1);

    let mut bob = w!(db.set::<User>().find(2)).unwrap().unwrap();
    assert_eq!(bob.age, None);
    bob.age = Some(5);
    assert_eq!(w!(db.set::<User>().update(&bob)).unwrap(), 1);
    assert_eq!(w!(db.set::<User>().find(2)).unwrap().unwrap(), bob);
    assert_eq!(w!(db.set::<User>().count()).unwrap(), 2);

    assert_eq!(w!(db.set::<User>().remove(2)).unwrap(), 1);
    assert_eq!(w!(db.set::<User>().remove(2)).unwrap(), 0);
    assert!(w!(db.set::<User>().find(2)).unwrap().is_none());

    let missing = User { id: 99, ..ann };
    let error = w!(db.set::<User>().update_returning(&missing)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
});

scenario!(ranges_span_statements_and_stay_atomic, |test, db| {
    w!(db.ensure_created(&[User::table_def()])).unwrap();
    let many: Vec<User> = (0..2500).map(|i| user(&format!("u{i}"), Some(i))).collect();
    assert_eq!(w!(db.set::<User>().add_range(&many)).unwrap(), 2500);
    assert_eq!(w!(db.set::<User>().add_range(&[])).unwrap(), 0);
    assert_eq!(w!(db.set::<User>().remove_range(&[1, 2, 3, 9999])).unwrap(), 3);

    test.sql("ALTER TABLE users ADD CONSTRAINT adult CHECK (age <> 7777)");
    let mut bad = many;
    bad[2400].age = Some(7777);
    let error = w!(db.set::<User>().add_range(&bad)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::CheckViolation);
    assert_eq!(w!(db.set::<User>().count()).unwrap(), 2497);
});

scenario!(every_type_round_trips, |_test, db| {
    w!(db.migrate(&[Everything::table_def()])).unwrap();
    #[cfg(feature = "chrono")]
    let ts: chrono::DateTime<chrono::Utc> = "2024-02-29T12:34:56.789012Z".parse().unwrap();
    let mut value = Everything {
        id: 1,
        small: i16::MIN,
        int: i32::MAX,
        big: i64::MIN,
        real: 1.5,
        double: -2.25,
        flag: true,
        text: "'; DROP TABLE everything; -- \" \\ ы".into(),
        uuid: Uuid::new_v4(),
        #[cfg(feature = "chrono")]
        chrono_ts: ts.naive_utc(),
        #[cfg(feature = "chrono")]
        chrono_tstz: ts,
        #[cfg(feature = "chrono")]
        chrono_date: ts.date_naive(),
        #[cfg(feature = "chrono")]
        chrono_time: ts.time(),
        #[cfg(feature = "chrono")]
        chrono_maybe: None,
        bytes: vec![0, 255, 1],
        tags: vec!["a,b".into(), "{}".into()],
        maybe_uuid: None,
        maybe_bytes: None,
        #[cfg(feature = "json")]
        json: serde_json::json!({"a": [1, null, "x"]}),
        #[cfg(feature = "decimal")]
        amount: "1234567.89".parse().unwrap(),
    };
    assert_eq!(w!(db.set::<Everything>().add_returning(&value)).unwrap(), value);
    value.id = 2;
    value.maybe_uuid = Some(Uuid::new_v4());
    value.maybe_bytes = Some(vec![]);
    #[cfg(feature = "chrono")]
    {
        value.chrono_maybe = Some(ts);
    }
    assert_eq!(w!(db.set::<Everything>().add_returning(&value)).unwrap(), value);
    // The generated schema is recognised as up to date, for every type.
    assert!(w!(db.migrate(&[Everything::table_def()])).unwrap().is_up_to_date());
});

scenario!(queries, |_test, db| {
    w!(db.ensure_created(&[User::table_def()])).unwrap();
    let rows = [("ann", Some(30)), ("bob", None), ("50%_x", Some(20)), ("50AAx", Some(20))];
    for (name, age) in rows {
        w!(db.set::<User>().add(&user(name, age))).unwrap();
    }
    macro_rules! found {
        ($($q:tt)*) => {
            names(&w!(db.set::<User>().query() $($q)* .order_by("id").to_list()).unwrap())
        };
    }
    assert_eq!(found!(.where_eq("name", "ann")), ["ann"]);
    assert_eq!(found!(.where_neq("age", 30)), ["50%_x", "50AAx"]);
    assert_eq!(found!(.where_null("age")), ["bob"]);
    assert_eq!(found!(.where_not_null("age").where_lt("age", 30)), ["50%_x", "50AAx"]);
    assert_eq!(found!(.where_between("age", 20, 29)).len(), 2);
    assert_eq!(found!(.where_in("name", vec!["ann", "bob"])), ["ann", "bob"]);
    assert_eq!(found!(.where_in("id", Vec::<i32>::new())).len(), 0);
    assert_eq!(found!(.where_not_in("id", Vec::<i32>::new())).len(), 4);
    assert_eq!(found!(.where_not_in("id", vec![1, 2])).len(), 2);
    assert_eq!(found!(.where_like("name", "50%_x")).len(), 2);
    assert_eq!(found!(.where_like("name", escape_like("50%_x"))), ["50%_x"]);
    assert_eq!(found!(.where_ilike("name", "ANN")), ["ann"]);
    // Parameters keep their order across groups, NULL tests and raw fragments.
    assert_eq!(
        found!(
            .where_gt("id", 0)
            .or(|q| q
                .where_null("age")
                .and(|q| q.where_eq("name", "ann").where_eq("age", 30))
                .where_raw("name = $2 AND age = $1", vec![Box::new(20), Box::new("50AAx")]))
            .where_lt("id", 100)
        ),
        ["ann", "bob", "50AAx"]
    );
    assert_eq!(found!(.or(|q| q)).len(), 4);
    assert_eq!(
        found!(.filter(User::AGE.ge(20).and(!User::NAME.like("50%")).or(User::AGE.is_null()))),
        ["ann", "bob"]
    );
    assert_eq!(found!(.filter(User::ID.is_in(vec![2, 3]))).len(), 2);

    let q = w!(db.set::<User>().query().order_by(User::AGE.asc()).order_by_desc("name").to_list());
    assert_eq!(names(&q.unwrap()), ["50AAx", "50%_x", "ann", "bob"]);
    let page = w!(db.set::<User>().query().order_by("id").paginate(2, 3).to_list()).unwrap();
    assert_eq!(names(&page), ["50AAx"]);

    // First / Single semantics.
    let q = w!(db.set::<User>().query().order_by_desc("id").first()).unwrap();
    assert_eq!(q.unwrap().name, "50AAx");
    assert!(w!(db.set::<User>().query().where_eq("id", 9).first_or_default()).unwrap().is_none());
    assert_eq!(w!(db.set::<User>().query().where_eq("id", 1).single()).unwrap().name, "ann");
    let e = w!(db.set::<User>().query().where_eq("id", 9).single()).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::NotFound);
    let e = w!(db.set::<User>().query().single()).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Validation);
    assert!(w!(db.set::<User>().query().single_or_default()).is_err());
    assert!(w!(db.set::<User>().query().where_eq("id", 9).single_or_default()).unwrap().is_none());

    // Aggregates see exactly the rows the query would return.
    assert_eq!(w!(db.set::<User>().query().count()).unwrap(), 4);
    assert_eq!(w!(db.set::<User>().query().limit(3).count()).unwrap(), 3);
    assert_eq!(w!(db.set::<User>().query().sum("age")).unwrap(), Some(70.0));
    assert_eq!(w!(db.set::<User>().query().sum_as::<i64>("age")).unwrap(), Some(70));
    assert_eq!(w!(db.set::<User>().query().max("age")).unwrap(), Some(30.0));
    assert_eq!(w!(db.set::<User>().query().order_by("id").limit(1).min("age")).unwrap(), Some(30.0));
    assert_eq!(w!(db.set::<User>().query().where_eq("id", 9).avg("age")).unwrap(), None);
    assert!(w!(db.set::<User>().query().where_eq("id", 1).any()).unwrap());
    assert!(!w!(db.set::<User>().query().where_eq("id", 9).any()).unwrap());
    let ages = w!(db.set::<User>().query().where_not_null("age").distinct().pluck::<i32>("age"));
    assert_eq!(ages.unwrap().len(), 2);
});

scenario!(unsafe_or_contradictory_queries_are_rejected, |_test, db| {
    w!(db.ensure_created(&[User::table_def()])).unwrap();
    w!(db.set::<User>().add(&user("ann", None))).unwrap();
    macro_rules! rejected {
        ($($q:tt)*) => {
            let e = w!(db.set::<User>().query() $($q)*).unwrap_err();
            assert_eq!(e.kind(), ErrorKind::Validation, "{}", stringify!($($q)*));
        };
    }
    rejected!(.where_eq("id = 1 OR 1", 1).to_list());
    rejected!(.order_by("id; DROP TABLE users").to_list());
    rejected!(.sum("age) FROM users --"));
    rejected!(.pluck::<i32>("1"));
    rejected!(.limit(-1).to_list());
    rejected!(.nowait().to_list());
    rejected!(.for_update().nowait().skip_locked().to_list());
    rejected!(.for_update().distinct().to_list());
    rejected!(.for_update().count());
    rejected!(.where_raw("id = $1", vec![]).to_list());
    rejected!(.delete());
    rejected!(.update(|s| s.set("age", 1)));
    rejected!(.where_eq("id", 1).update(|s| s));
    rejected!(.where_eq("id", 1).limit(1).delete());
    let e = w!(db.set::<User>().restore(1)).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Validation);
    assert_eq!(w!(db.set::<User>().count()).unwrap(), 1);
});

scenario!(identifiers_are_quoted, |test, db| {
    test.sql("CREATE SCHEMA reserved");
    w!(db.migrate(&[Reserved::table_def()])).unwrap();
    assert!(w!(db.migrate(&[Reserved::table_def()])).unwrap().is_up_to_date());
    let row = Reserved { select: 1, group: "x".into(), note: 0 };
    w!(db.set::<Reserved>().add(&row)).unwrap();
    let found = w!(db.set::<Reserved>().query().filter(Reserved::GROUP.eq("x")).single());
    assert_eq!(found.unwrap(), row);
});

scenario!(soft_delete_everywhere, |_test, db| {
    w!(db.ensure_created(&[User::table_def(), Note::table_def()])).unwrap();
    let notes: Vec<Note> = ["a", "b", "c"].iter().map(|t| note(t, None, None)).collect();
    w!(db.set::<Note>().add_range(&notes)).unwrap();

    w!(db.set::<Note>().remove(notes[0].id)).unwrap();
    db.remove_entity(&notes[1]);
    assert_eq!(w!(db.save_changes()).unwrap(), 1);
    assert_eq!(w!(db.set::<Note>().query().where_eq("title", "c").delete()).unwrap(), 1);

    assert_eq!(w!(db.set::<Note>().count()).unwrap(), 0);
    assert_eq!(w!(db.set::<Note>().with_deleted().count()).unwrap(), 3);
    assert!(w!(db.set::<Note>().find(notes[0].id)).unwrap().is_none());
    w!(db.set::<Note>().restore(notes[0].id)).unwrap();
    assert_eq!(w!(db.set::<Note>().all()).unwrap().len(), 1);
    w!(db.set::<Note>().force_remove(notes[0].id)).unwrap();
    assert_eq!(w!(db.set::<Note>().with_deleted().count()).unwrap(), 2);
});

scenario!(global_filters_cannot_be_bypassed, |_test, db| {
    w!(db.ensure_created(&[User::table_def(), Note::table_def()])).unwrap();
    for (name, age) in [("ann", 1), ("bob", 2), ("cat", 3)] {
        w!(db.set::<User>().add(&user(name, Some(age)))).unwrap();
    }
    let mut hidden = note("hidden", Some(1), None);
    hidden.is_deleted = true;
    w!(db.set::<Note>().add_range(&[hidden, note("shown", Some(1), None)])).unwrap();

    // The OR must not swallow the other conditions.
    db.add_global_filter::<User>("name = 'ann' OR name = 'bob'");
    db.add_global_filter::<Note>("title = 'shown' OR title = 'hidden'");
    assert_eq!(w!(db.set::<User>().count()).unwrap(), 2);
    assert!(w!(db.set::<User>().find(3)).unwrap().is_none());
    assert_eq!(w!(db.set::<User>().query().where_eq("id", 3).count()).unwrap(), 0);
    let loaded = w!(db.set::<User>().include_many::<Note>("owner").all()).unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].related.len(), 1);
    assert_eq!(loaded[0].related[0].title, "shown");

    // Writes respect it too.
    let cat = User { id: 3, name: "hacked".into(), age: None };
    assert_eq!(w!(db.set::<User>().update(&cat)).unwrap(), 0);
    assert_eq!(w!(db.set::<User>().remove(3)).unwrap(), 0);
    assert_eq!(w!(db.set::<User>().remove_range(&[3])).unwrap(), 0);
    db.update(&cat);
    db.remove::<User, _>(3);
    assert_eq!(w!(db.save_changes()).unwrap(), 0);
    db.clear_all_global_filters();
    assert_eq!(w!(db.set::<User>().find(3)).unwrap().unwrap().name, "cat");
});

scenario!(relationships_with_any_key_type, |_test, db| {
    w!(db.ensure_created(&[User::table_def(), Note::table_def()])).unwrap();
    let ann = w!(db.set::<User>().add_returning(&user("ann", None))).unwrap();
    w!(db.set::<User>().add(&user("bob", None))).unwrap();
    let root = note("root", Some(ann.id), None);
    let children = [
        note("c1", Some(ann.id), Some(root.id)),
        note("c2", None, Some(root.id)),
    ];
    w!(db.set::<Note>().add(&root)).unwrap();
    w!(db.set::<Note>().add_range(&children)).unwrap();

    let queries = Arc::new(Counter::default());
    db.add_interceptor(queries.clone());
    let users = w!(db.set::<User>().query().order_by("id").include_many::<Note>("owner")).unwrap();
    assert_eq!((users[0].related.len(), users[1].related.len()), (2, 0));
    let trees = w!(db.set::<Note>().query().where_eq("title", "root").include_many::<Note>("parent"));
    assert_eq!(trees.unwrap()[0].related.len(), 2);
    let owned = w!(db.set::<Note>().query().order_by("title").include_one::<User>("owner")).unwrap();
    let owners: Vec<_> = owned.iter().map(|n| n.related.as_ref().map(|u| u.name.as_str())).collect();
    assert_eq!(owners, [Some("ann"), None, Some("ann")]);
    // Two statements per call, not one per parent.
    assert_eq!(queries.0.lock().unwrap().len(), 6);

    let one = w!(db.set::<Note>().include_one::<Note>("parent").find(children[0].id)).unwrap();
    assert_eq!(one.unwrap().related, Some(root.clone()));
    assert!(w!(db.set::<Note>().include_many::<Note>("parent").find(Uuid::new_v4())).unwrap().is_none());
    assert!(w!(db.set::<Note>().query().include_one::<User>("title; --")).is_err());

    // A soft-deleted target disappears from the relation, not the parent.
    w!(db.set::<Note>().remove(root.id)).unwrap();
    let one = w!(db.set::<Note>().include_one::<Note>("parent").find(children[0].id)).unwrap();
    assert_eq!(one.unwrap().related, None);
});

scenario!(unit_of_work, |test, db| {
    w!(db.ensure_created(&[User::table_def()])).unwrap();
    db.add(&user("ann", None));
    db.add(&user("bob", None));
    db.update(&User { id: 1, name: "ann2".into(), age: Some(1) });
    db.remove::<User, _>(2);
    let s = db.change_summary();
    assert_eq!((s.added, s.modified, s.deleted), (2, 1, 1));
    // Changes run in the order they were queued.
    assert_eq!(w!(db.save_changes()).unwrap(), 4);
    assert!(!db.has_changes());
    assert_eq!(names(&w!(db.set::<User>().all()).unwrap()), ["ann2"]);

    // A failure persists nothing, keeps the queue, and repeating it does not duplicate.
    test.sql("CREATE UNIQUE INDEX one_name ON users (name)");
    db.add(&user("cat", None));
    db.add(&user("ann2", None));
    for _ in 0..2 {
        let e = w!(db.save_changes()).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::UniqueViolation);
        assert_eq!(db.pending_count(), 2);
        assert_eq!(test.scalar("SELECT count(*) FROM users"), "1");
    }
    test.sql("DROP INDEX one_name");
    assert_eq!(w!(db.save_changes()).unwrap(), 2);
    assert_eq!(w!(db.save_changes()).unwrap(), 0);
    assert_eq!(test.scalar("SELECT count(*) FROM users"), "3");
});

scenario!(optimistic_concurrency, |test, db| {
    w!(db.ensure_created(&[Doc::table_def()])).unwrap();
    let doc = Doc { id: 0, body: "v0".into(), version: 7 };
    let first = w!(db.set::<Doc>().add_returning(&doc)).unwrap();
    assert_eq!(first.version, 7);
    let edited = Doc { body: "v1".into(), ..first.clone() };
    let second = w!(db.set::<Doc>().update_returning(&edited)).unwrap();
    assert_eq!((second.version, second.body.as_str()), (8, "v1"));

    // Every way of writing a stale copy conflicts and changes nothing.
    macro_rules! conflict {
        ($e:expr) => {
            assert_eq!(w!($e).unwrap_err().kind(), ErrorKind::ConcurrencyConflict)
        };
    }
    conflict!(db.set::<Doc>().update(&first));
    conflict!(db.set::<Doc>().update_returning(&first));
    conflict!(db.set::<Doc>().remove_entity(&first));
    db.update(&first);
    conflict!(db.save_changes());
    db.discard_changes();
    db.remove_entity(&first);
    conflict!(db.save_changes());
    db.discard_changes();
    // Updating the same stale copy twice in one unit of work conflicts as a whole.
    db.update(&second);
    db.update(&second);
    conflict!(db.save_changes());
    db.discard_changes();
    assert_eq!(test.scalar("SELECT body || version FROM docs"), "v18");

    // Compare-and-swap: the second identical attempt no longer matches.
    for expected in [1, 0] {
        let q = db.set::<Doc>();
        let mut q = q;
        let swapped = w!(q
            .query()
            .where_eq("id", second.id)
            .where_eq("body", "v1")
            .update(|s| s.set("body", "v2")));
        assert_eq!(swapped.unwrap(), expected);
    }
    assert_eq!(test.scalar("SELECT body || version FROM docs"), "v29");
    assert_eq!(w!(db.set::<Doc>().remove(second.id)).unwrap(), 1);
});

scenario!(schema_mismatch_is_an_error_not_a_panic, |test, db| {
    test.sql("CREATE TABLE users (id int, name text, age text); INSERT INTO users VALUES (1, NULL, 'x')");
    let e = w!(db.set::<User>().all()).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Decode);
    assert!(e.to_string().contains("\"name\" of users"), "{e}");
    let e = w!(db.raw_query::<User>("SELECT 1 AS id", &[])).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Decode);
});

scenario!(errors_are_classified_by_sqlstate, |test, db| {
    test.sql(
        "CREATE TABLE users (id serial PRIMARY KEY, name text NOT NULL UNIQUE CHECK (name <> ''), age int REFERENCES users)",
    );
    macro_rules! kind {
        ($sql:expr) => {{
            let e = w!(db.raw_execute($sql, &[])).unwrap_err();
            (e.kind(), e.sqlstate().unwrap_or("").to_string(), e.is_constraint_violation())
        }};
    }
    w!(db.raw_execute("INSERT INTO users(name) VALUES ('a')", &[])).unwrap();
    use ErrorKind::*;
    assert_eq!(kind!("INSERT INTO users(name) VALUES ('a')"), (UniqueViolation, "23505".into(), true));
    assert_eq!(kind!("INSERT INTO users(name) VALUES (NULL)"), (NotNullViolation, "23502".into(), true));
    assert_eq!(kind!("INSERT INTO users(name) VALUES ('')"), (CheckViolation, "23514".into(), true));
    assert_eq!(kind!("INSERT INTO users(name, age) VALUES ('b', 9)"), (ForeignKeyViolation, "23503".into(), true));
    assert_eq!(kind!("SELECT nope"), (Query, "42703".into(), false));
    // `SET` cannot be prepared with a result, but it can be executed.
    w!(db.raw_execute("SET statement_timeout = 50", &[])).unwrap();
    assert_eq!(kind!("SELECT pg_sleep(5)"), (QueryCanceled, "57014".into(), false));
});

#[derive(Default)]
struct Counter(Mutex<Vec<(&'static str, Option<&'static str>)>>);
impl QueryInterceptor for Counter {
    fn after_query(&self, event: &QueryEvent) {
        self.0.lock().unwrap().push((event.operation, event.table));
    }
}
struct Deny;
impl QueryInterceptor for Deny {
    fn before_query(&self, _: &QueryEvent) -> bool {
        false
    }
}

scenario!(interceptors_see_every_operation_and_can_suppress, |test, db| {
    w!(db.ensure_created(&[User::table_def(), Doc::table_def()])).unwrap();
    let log = Arc::new(Counter::default());
    db.add_interceptor(log.clone());
    w!(db.set::<User>().add_range(&[user("a", None), user("b", None)])).unwrap();
    w!(db.set::<User>().remove_range(&[1])).unwrap();
    db.add(&user("c", None));
    w!(db.save_changes()).unwrap();
    w!(db.raw_execute("SELECT 1", &[])).unwrap();
    let users = Some("users");
    assert_eq!(
        *log.0.lock().unwrap(),
        [("INSERT", users), ("DELETE", users), ("INSERT", users), ("RAW", None)]
    );

    db.add_interceptor(Arc::new(Deny));
    assert_eq!(w!(db.set::<User>().count()).unwrap(), 0);
    assert_eq!(w!(db.set::<User>().query().max("age")).unwrap(), None);
    // Suppressed is not the same as conflicting.
    let doc = Doc { id: 1, body: "x".into(), version: 0 };
    assert_eq!(w!(db.set::<Doc>().update(&doc)).unwrap(), 0);
    assert_eq!(test.scalar("SELECT count(*) FROM users"), "2");
});

scenario!(auto_migration_never_destroys_implicitly, |test, db| {
    test.sql(
        "CREATE TABLE users (id serial PRIMARY KEY, full_name text, age bigint);
         INSERT INTO users(full_name, age) VALUES ('precious', 1)",
    );
    let e = w!(db.migrate(&[User::table_def()])).unwrap_err().to_string();
    assert!(e.contains("DropColumn(users.full_name)") && e.contains("RenameColumn"), "{e}");
    assert_eq!(test.scalar("SELECT full_name FROM users"), "precious");

    let preview = w!(db.migration_sql(&[User::table_def()])).unwrap();
    assert_eq!(preview.operations.len(), 3);
    assert_eq!(preview.risk, Some(MigrationRisk::Destructive));

    let rename = MigrationOp::RenameColumn {
        table_name: "users".into(),
        from: "full_name".into(),
        to: "name".into(),
    };
    w!(db.apply_migration("rename", &[rename])).unwrap();
    let mut m = db.migrator();
    w!(m.auto_migrate_destructive(&[User::table_def()])).unwrap();
    assert!(w!(db.migrate(&[User::table_def()])).unwrap().is_up_to_date());
    assert_eq!(w!(db.set::<User>().all()).unwrap(), [User { id: 1, name: "precious".into(), age: Some(1) }]);
});

scenario!(versioned_migrations, |test, db| {
    let raw = |sql: &str| vec![MigrationOp::RawSql(sql.into())];
    let first = Migration::new(1, "create", raw("CREATE TABLE a (x int); INSERT INTO a VALUES (1)"))
        .down(raw("DROP TABLE a"))
        .allow_raw_sql();
    let index = Migration::new(2, "index", raw("CREATE INDEX CONCURRENTLY a_x ON a (x)"))
        .non_transactional()
        .allow_raw_sql();
    let drop_op = MigrationOp::DropColumn { table_name: "a".into(), column_name: "x".into() };
    let drop = Migration::new(3, "drop", vec![drop_op]);
    macro_rules! migrator { ($m:ident($($arg:expr),*)) => {{ let mut m = db.migrator(); w!(m.$m($($arg),*)) }}; }

    // Read-only calls create nothing.
    assert_eq!(migrator!(status(std::slice::from_ref(&first))).unwrap()[0].state, MigrationState::Pending);
    assert_eq!(test.scalar("SELECT to_regclass('__rustorm_migrations')::text"), "NULL");

    assert_eq!(migrator!(run(std::slice::from_ref(&first))).unwrap(), [1]);
    assert_eq!(migrator!(run(&[first.clone(), index.clone()])).unwrap(), [2]);
    assert_eq!(migrator!(run(&[first.clone(), index.clone()])).unwrap(), [] as [i64; 0]);
    assert_eq!(test.scalar("SELECT count(*) FROM __rustorm_migrations WHERE checksum LIKE 'fnv1a:%' AND execution_time_ms >= 0"), "2");

    let e = migrator!(run(&[first.clone(), index.clone(), drop.clone()])).unwrap_err();
    assert!(e.to_string().contains("allow_destructive"), "{e}");
    let edited = Migration::new(1, "create", raw("CREATE TABLE a (y int)")).allow_raw_sql();
    let e = migrator!(run(&[edited.clone(), index.clone()])).unwrap_err();
    assert!(e.to_string().contains("changed after"), "{e}");
    let states = migrator!(status(&[edited, drop.clone()])).unwrap();
    let states: Vec<_> = states.into_iter().map(|s| s.state).collect();
    assert_eq!(states, [MigrationState::Changed, MigrationState::Missing, MigrationState::Pending]);
    for bad in [vec![index.clone(), first.clone()], vec![first.clone(), first.clone()]] {
        assert_eq!(migrator!(run(&bad)).unwrap_err().kind(), ErrorKind::Migration);
    }
    let same_name = Migration::new(9, "create", vec![]);
    assert!(migrator!(run(&[first.clone(), same_name])).is_err());

    // A failing batch leaves neither schema changes nor history behind.
    let good = Migration::new(4, "good", raw("CREATE TABLE b (x int)")).allow_raw_sql();
    let bad = Migration::new(5, "bad", raw("SELECT 1/0")).allow_raw_sql();
    let e = migrator!(run(&[first.clone(), index.clone(), good.clone(), bad])).unwrap_err();
    assert!(e.to_string().contains("migration 5 \"bad\" failed at operation 1"), "{e}");
    assert_eq!(test.scalar("SELECT to_regclass('b')::text"), "NULL");
    let late = Migration::new(5, "late", vec![]);
    migrator!(run(&[first.clone(), index.clone(), late.clone()])).unwrap();
    let e = migrator!(run(&[first.clone(), index.clone(), good, late.clone()])).unwrap_err();
    assert!(e.to_string().contains("older than the latest"), "{e}");

    // Undo in reverse order, only where that is defined.
    assert!(migrator!(rollback_last(&[late])).unwrap_err().to_string().contains("down()"));
    test.sql("DELETE FROM __rustorm_migrations WHERE version > 1");
    assert_eq!(migrator!(rollback_last(std::slice::from_ref(&first))).unwrap(), Some(1));
    assert_eq!(migrator!(rollback_last(&[first])).unwrap(), None);
    assert_eq!(test.scalar("SELECT to_regclass('a')::text"), "NULL");
    // The session lock was released and the timeout restored.
    assert_eq!(test.scalar("SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND database = (SELECT oid FROM pg_database WHERE datname = current_database())"), "0");
});

scenario!(history_of_version_0_2_is_upgraded, |test, db| {
    test.sql(
        "CREATE TABLE __rustorm_migrations (id SERIAL PRIMARY KEY, name VARCHAR(255) NOT NULL UNIQUE,
            applied_at TIMESTAMP NOT NULL DEFAULT NOW());
         INSERT INTO __rustorm_migrations(name) VALUES ('001_old')",
    );
    assert_eq!(w!(db.applied_migrations()).unwrap(), ["001_old"]);
    let op = MigrationOp::RawSql("SELECT 1/0".into());
    assert_eq!(w!(db.apply_migration("001_old", &[op])).unwrap(), 0);
    let op = |n: i32| [MigrationOp::RawSql(format!("CREATE TABLE t{n} (x int)"))];
    // Raw SQL that was not applied yet needs a confirmation.
    let e = w!(db.apply_migration("002_new", &op(1))).unwrap_err().to_string();
    assert!(e.contains("RawSql") && e.contains("apply_destructive"), "{e}");
    assert_eq!(test.scalar("SELECT to_regclass('t1')::text"), "NULL");
    let mut m = db.migrator();
    w!(m.apply_destructive("002_new", &op(1))).unwrap();
    assert_eq!(w!(db.apply_migration("002_new", &op(1))).unwrap(), 0);
    let e = w!(db.apply_migration("002_new", &op(2))).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::Migration);
});

scenario!(dropping_tables_is_exact, |test, db| {
    w!(db.ensure_created(&[User::table_def(), Note::table_def()])).unwrap();
    assert!(w!(db.ensure_deleted(&["users; DROP TABLE notes"])).is_err());
    // Something else depends on it, so nothing is dropped.
    assert!(w!(db.ensure_deleted(&["users"])).is_err());
    assert_eq!(test.scalar("SELECT to_regclass('users')::text"), "users");
    w!(db.ensure_deleted(&["users", "notes"])).unwrap();
    assert_eq!(test.scalar("SELECT to_regclass('users')::text"), "NULL");
});

scenario!(transactions_and_savepoints, |test, db| {
    w!(db.ensure_created(&[User::table_def()])).unwrap();
    let mut tx = w!(db.begin_transaction()).unwrap();
    let ann = w!(tx.set::<User>().add_returning(&user("ann", None))).unwrap();
    {
        let mut sp = w!(tx.savepoint()).unwrap();
        w!(sp.set::<User>().add(&user("undone", None))).unwrap();
        // The failed statement only poisons the savepoint.
        assert!(w!(sp.raw_execute("SELECT 1/0", &[])).is_err());
        let e = w!(sp.commit()).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::TransactionAborted);
    }
    {
        let mut sp = w!(tx.savepoint()).unwrap();
        let mut inner = w!(sp.savepoint()).unwrap();
        // More rows than one statement holds: nests another savepoint.
        let many: Vec<User> = (0..1001).map(|_| user("kept", None)).collect();
        w!(inner.set::<User>().add_range(&many)).unwrap();
        w!(inner.commit()).unwrap();
        w!(sp.commit()).unwrap();
    }
    assert_eq!(test.scalar("SELECT count(*) FROM users"), "0");
    assert_eq!(w!(tx.set::<User>().query().where_eq("id", ann.id).for_update().single()).unwrap(), ann);
    w!(tx.commit()).unwrap();
    assert_eq!(test.scalar("SELECT count(*) FROM users"), "1002");

    let mut tx = w!(db.begin_transaction()).unwrap();
    w!(tx.set::<User>().remove(ann.id)).unwrap();
    w!(tx.rollback()).unwrap();
    {
        let mut tx = w!(db.begin_transaction()).unwrap();
        w!(tx.set::<User>().remove(ann.id)).unwrap();
        // Dropped without commit.
    }
    assert!(w!(db.set::<User>().find(ann.id)).unwrap().is_some());

    // A failed statement whose error was ignored must not look committed.
    let mut tx = w!(db.begin_transaction()).unwrap();
    w!(tx.set::<User>().add(&user("lost", None))).unwrap();
    let _ = w!(tx.raw_execute("SELECT 1/0", &[]));
    assert_eq!(w!(tx.commit()).unwrap_err().kind(), ErrorKind::TransactionAborted);
    assert_eq!(w!(db.set::<User>().query().where_eq("name", "lost").count()).unwrap(), 0);

    // Failures detected by COMMIT itself are definite, not unknown.
    test.sql("CREATE TABLE d (x int PRIMARY KEY DEFERRABLE INITIALLY DEFERRED)");
    let mut tx = w!(db.begin_transaction()).unwrap();
    w!(tx.raw_execute("INSERT INTO d VALUES (1), (1)", &[])).unwrap();
    assert_eq!(w!(tx.commit()).unwrap_err().kind(), ErrorKind::UniqueViolation);
});

#[derive(Debug, Clone, PartialEq, Entity)]
#[table("aliases")]
struct Aliases {
    id: i32,
    #[sql_type("INT")]
    int: i32,
    #[cfg(feature = "time")]
    #[sql_type("timestamp with time zone")]
    at: OffsetDateTime,
    #[sql_type("DECIMAL(10, 2)")]
    amount: String,
    #[sql_type("CHARACTER VARYING(20)")]
    code: String,
    #[sql_type("BOOL")]
    flag: bool,
}

scenario!(schema_comparison_settles, |test, db| {
    w!(db.migrate(&[Aliases::table_def()])).unwrap();
    let again = w!(db.migrate(&[Aliases::table_def()])).unwrap();
    assert!(again.is_up_to_date(), "{again}");

    // A foreign key under a name Rustorm did not choose is dropped as well.
    w!(db.migrate(&[User::table_def()])).unwrap();
    test.sql("ALTER TABLE users ADD CONSTRAINT \"by 'hand'\" FOREIGN KEY (age) REFERENCES users (id)");
    let mut m = db.migrator();
    let result = w!(m.auto_migrate_destructive(&[User::table_def()])).unwrap();
    assert_eq!(result.operations, ["DropForeignKey(users.age)"]);
    assert_eq!(test.scalar("SELECT count(*) FROM pg_constraint WHERE contype = 'f'"), "0");
});

scenario!(a_stale_update_does_not_undelete, |test, db| {
    w!(db.ensure_created(&[User::table_def(), Note::table_def()])).unwrap();
    let stale = note("a", None, None);
    w!(db.set::<Note>().add(&stale)).unwrap();
    w!(db.set::<Note>().remove(stale.id)).unwrap();
    assert_eq!(w!(db.set::<Note>().update(&stale)).unwrap(), 0);
    db.update(&stale);
    assert_eq!(w!(db.save_changes()).unwrap(), 0);
    assert_eq!(test.scalar("SELECT is_deleted FROM notes"), "t");
    assert_eq!(w!(db.set::<Note>().with_deleted().limit(0).first()).unwrap(), None);
});

#[cfg(feature = "time")]
#[derive(Debug, Clone, PartialEq, Entity)]
#[table("moments")]
struct Moment {
    #[primary_key]
    id: i32,
    at: OffsetDateTime,
    local: PrimitiveDateTime,
    day: Date,
    clock: Time,
    ends: Option<OffsetDateTime>,
    day_off: Option<Date>,
    alarm: Option<Time>,
    planned: Option<PrimitiveDateTime>,
}

#[cfg(feature = "time")]
fn moment(id: i32, at: OffsetDateTime) -> Moment {
    let utc = at.to_offset(UtcOffset::UTC);
    Moment {
        id,
        at,
        local: PrimitiveDateTime::new(utc.date(), utc.time()),
        day: utc.date(),
        clock: utc.time(),
        ends: None,
        day_off: None,
        alarm: None,
        planned: None,
    }
}

#[cfg(feature = "time")]
fn utc(year: i32, month: Month, day: u8, micros: u32) -> OffsetDateTime {
    let date = Date::from_calendar_date(year, month, day).unwrap();
    date.with_hms_micro(23, 59, 59, micros).unwrap().assume_utc()
}

#[cfg(feature = "time")]
scenario!(time_values_round_trip, |test, db| {
    let sql = Moment::table_def();
    let types: Vec<_> = sql.columns.iter().map(|c| (c.sql_type.as_str(), c.nullable)).collect();
    assert_eq!(types[1..5], [("TIMESTAMPTZ", false), ("TIMESTAMP", false), ("DATE", false), ("TIME", false)]);
    assert_eq!(types[5..], [("TIMESTAMPTZ", true), ("DATE", true), ("TIME", true), ("TIMESTAMP", true)]);
    w!(db.migrate(std::slice::from_ref(&sql))).unwrap();
    assert!(w!(db.migrate(&[sql])).unwrap().is_up_to_date());

    let samples = [
        utc(2024, Month::February, 29, 789_012), // leap day
        utc(2000, Month::January, 1, 0),
        utc(1999, Month::December, 31, 999_999), // before PostgreSQL's epoch
        utc(1969, Month::December, 31, 1),       // before the Unix epoch
        utc(1900, Month::February, 28, 1),
        utc(1, Month::January, 1, 0),
        utc(9999, Month::December, 31, 999_999), // the largest year `time` has by default
    ];
    for (id, at) in samples.into_iter().enumerate() {
        let mut row = moment(id as i32, at);
        if id % 2 == 0 {
            row.ends = Some(at);
            row.day_off = Some(at.date());
            row.alarm = Some(at.time());
            row.planned = Some(row.local);
        }
        assert_eq!(w!(db.set::<Moment>().add_returning(&row)).unwrap(), row);
    }
    // What the server stored, read independently of the Rust conversions.
    let text = "SELECT (at AT TIME ZONE 'UTC')::text || '|' || local || '|' || day || '|' || clock FROM moments";
    assert_eq!(
        test.scalar(&format!("{text} WHERE id = 0")),
        "2024-02-29 23:59:59.789012|2024-02-29 23:59:59.789012|2024-02-29|23:59:59.789012"
    );
    assert!(test.scalar(&format!("{text} WHERE id = 3")).starts_with("1969-12-31 23:59:59.000001|"));
});

#[cfg(feature = "time")]
scenario!(time_offsets_are_instants, |test, db| {
    w!(db.ensure_created(&[Moment::table_def()])).unwrap();
    let noon = utc(2025, Month::March, 1, 0).replace_time(Time::from_hms(12, 0, 0).unwrap());
    let offsets = [
        UtcOffset::UTC,
        UtcOffset::from_hms(5, 0, 0).unwrap(), // Asia/Dushanbe
        UtcOffset::from_hms(-3, -30, 0).unwrap(),
    ];
    // The session time zone must not matter for binary parameters.
    w!(db.raw_execute("SET TIME ZONE 'Asia/Dushanbe'", &[])).unwrap();
    for (id, offset) in offsets.into_iter().enumerate() {
        let local = noon.to_offset(offset);
        let stored = w!(db.set::<Moment>().add_returning(&moment(id as i32, local))).unwrap();
        // The same instant, but the offset itself is not kept.
        assert_eq!(stored.at, noon);
        assert_eq!(stored.at.offset(), UtcOffset::UTC);
    }
    assert_eq!(test.scalar("SELECT count(DISTINCT at) FROM moments"), "1");
    // An offset can move the date.
    let evening = OffsetDateTime::new_in_offset(
        Date::from_calendar_date(2025, Month::March, 1).unwrap(),
        Time::from_hms(1, 0, 0).unwrap(),
        offsets[1],
    );
    w!(db.set::<Moment>().add(&moment(9, evening))).unwrap();
    let sql = "SELECT (at AT TIME ZONE 'UTC')::text FROM moments WHERE id = 9";
    assert_eq!(test.scalar(sql), "2025-02-28 20:00:00");
});

#[cfg(feature = "time")]
scenario!(time_precision_and_limits, |test, db| {
    w!(db.ensure_created(&[Moment::table_def()])).unwrap();
    // PostgreSQL stores microseconds. The rest is cut off towards 2000-01-01.
    let after = utc(2025, Month::March, 1, 5) + Span::nanoseconds(999);
    let before = utc(1990, Month::March, 1, 5) + Span::nanoseconds(1);
    w!(db.set::<Moment>().add(&moment(1, after))).unwrap();
    w!(db.set::<Moment>().add(&moment(2, before))).unwrap();
    let row = w!(db.set::<Moment>().find(1)).unwrap().unwrap();
    assert_eq!(row.at, utc(2025, Month::March, 1, 5));
    assert_eq!(row.clock.nanosecond(), 5_000);
    let row = w!(db.set::<Moment>().find(2)).unwrap().unwrap();
    assert_eq!(row.at, utc(1990, Month::March, 1, 6));

    // Values that `time` cannot represent are errors, never wrong dates or panics.
    for bad in ["infinity", "-infinity", "20000-01-01"] {
        test.sql(&format!("UPDATE moments SET at = '{bad}' WHERE id = 1"));
        assert!(w!(db.set::<Moment>().find(1)).is_err(), "{bad}");
    }
    test.sql("UPDATE moments SET at = now(), day = 'infinity' WHERE id = 1");
    assert!(w!(db.set::<Moment>().find(1)).is_err());
    // TIME '24:00:00' exists in PostgreSQL only; it reads as midnight.
    test.sql("UPDATE moments SET day = now(), clock = '24:00:00' WHERE id = 1");
    assert_eq!(w!(db.set::<Moment>().find(1)).unwrap().unwrap().clock, Time::MIDNIGHT);
});

#[cfg(feature = "time")]
scenario!(time_in_queries_and_transactions, |_test, db| {
    w!(db.ensure_created(&[Moment::table_def()])).unwrap();
    let start = utc(2024, Month::February, 28, 0);
    for day in 0..4 {
        let mut row = moment(day, start + Span::days(i64::from(day)));
        row.ends = (day != 0).then(|| row.at + Span::hours(1));
        w!(db.set::<Moment>().add(&row)).unwrap();
    }
    let cut = (start + Span::days(1)).to_offset(UtcOffset::from_hms(5, 0, 0).unwrap());
    let later = w!(db.set::<Moment>().query().filter(Moment::AT.gt(cut)).order_by(Moment::AT.desc()).to_list());
    assert_eq!(later.unwrap().iter().map(|m| m.id).collect::<Vec<_>>(), [3, 2]);
    let leap = Date::from_calendar_date(2024, Month::February, 29).unwrap();
    assert_eq!(w!(db.set::<Moment>().query().where_eq("day", leap).single()).unwrap().id, 1);
    assert_eq!(w!(db.set::<Moment>().query().filter(Moment::ENDS.is_null()).count()).unwrap(), 1);
    // Expiry: `now` comes from the caller, so no clock or zone is implied.
    let now = start + Span::days(2) + Span::minutes(30);
    assert_eq!(w!(db.set::<Moment>().query().filter(Moment::ENDS.le(now)).count()).unwrap(), 1);
    let sql = "SELECT * FROM moments WHERE at + $1 * interval '1 minute' <= $2 ORDER BY id";
    assert_eq!(w!(db.raw_query::<Moment>(sql, &[&30.0f64, &now])).unwrap().len(), 3);

    let mut row = w!(db.set::<Moment>().find(3)).unwrap().unwrap();
    let old = row.clone();
    row.ends = None;
    row.at += Span::microseconds(1);
    let mut tx = w!(db.begin_transaction()).unwrap();
    assert_eq!(w!(tx.set::<Moment>().update(&row)).unwrap(), 1);
    assert_eq!(w!(tx.set::<Moment>().find(3)).unwrap().unwrap(), row);
    w!(tx.rollback()).unwrap();
    assert_eq!(w!(db.set::<Moment>().find(3)).unwrap().unwrap(), old);
    // The unit of work tracks and writes them like any other value.
    db.update(&row);
    w!(db.save_changes()).unwrap();
    assert_eq!(w!(db.set::<Moment>().find(3)).unwrap().unwrap(), row);
});

#[derive(Debug, Clone, PartialEq, Entity)]
#[table("shop.items")]
struct Item {
    #[primary_key]
    code: String,
    #[sql_default("'new'")]
    state: String,
    #[sql_default("0")]
    stock: i32,
    note: Option<String>,
}

fn alter(what: &str) -> String {
    format!("ALTER TABLE shop.items {what}")
}

scenario!(schema_drift_is_detected_and_classified, |test, db| {
    use MigrationRisk::{Additive, Destructive, PotentiallyIncompatible};
    let tables = [Item::table_def()];
    test.sql("CREATE SCHEMA shop; CREATE TABLE items (code int)"); // the other one is a decoy
    w!(db.migrate(&tables)).unwrap();
    assert!(w!(db.migrate(&tables)).unwrap().is_up_to_date());
    test.sql("INSERT INTO shop.items (code, note) VALUES ('a', 'x'), ('b', 'y')");
    assert_eq!(test.scalar("SELECT state || stock FROM shop.items WHERE code = 'a'"), "new0");

    // Each kind of drift is seen, classified and repaired without touching the rows.
    let rows = "SELECT string_agg(code || state || stock || note, ',' ORDER BY code) FROM shop.items";
    for (drift, operation, risk) in [
        ("ALTER state DROP NOT NULL", "SetNotNull(shop.items.state)", PotentiallyIncompatible),
        ("ALTER note SET NOT NULL", "DropNotNull(shop.items.note)", PotentiallyIncompatible),
        ("ALTER stock DROP DEFAULT", "SetDefault(shop.items.stock = ?)", Additive),
        ("ALTER state SET DEFAULT 'old'", "SetDefault(shop.items.state = ?)", Additive),
        ("DROP CONSTRAINT items_pkey", "AddPrimaryKey(shop.items.code)", PotentiallyIncompatible),
    ] {
        test.sql(&alter(drift));
        let plan = w!(db.migration_sql(&tables)).unwrap();
        assert_eq!((plan.operations.as_slice(), plan.risk), ([operation.to_string()].as_slice(), Some(risk)));
        w!(db.migrate(&tables)).unwrap();
        assert!(w!(db.migration_sql(&tables)).unwrap().is_up_to_date(), "{drift}");
        assert_eq!(test.scalar(rows), "anew0x,bnew0y");
    }

    // A default that only the database has is left alone, and does not count as drift.
    test.sql(&alter("ALTER note SET DEFAULT 'n/a'"));
    assert!(w!(db.migrate(&tables)).unwrap().is_up_to_date());

    // Existing rows that do not fit stop everything, including the harmless part.
    test.sql(&alter("ALTER state DROP NOT NULL, ALTER stock DROP DEFAULT"));
    test.sql("UPDATE shop.items SET state = NULL WHERE code = 'a'");
    let e = w!(db.migrate(&tables)).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::NotNullViolation);
    assert_eq!(w!(db.migration_sql(&tables)).unwrap().operations.len(), 2);
    test.sql("UPDATE shop.items SET state = 'new'");
    test.sql(&alter("DROP CONSTRAINT items_pkey"));
    test.sql("INSERT INTO shop.items VALUES ('a', 'new', 0, 'twice')");
    assert_eq!(w!(db.migrate(&tables)).unwrap_err().kind(), ErrorKind::UniqueViolation);
    assert_eq!(test.scalar("SELECT count(*) FROM shop.items"), "3");
    test.sql("DELETE FROM shop.items WHERE note = 'twice'");
    w!(db.migrate(&tables)).unwrap();

    // Another key loses a guarantee, so it needs the destructive call.
    test.sql(&alter("DROP CONSTRAINT items_pkey, ADD CONSTRAINT \"by 'hand'\" PRIMARY KEY (note)"));
    let plan = w!(db.migration_sql(&tables)).unwrap();
    assert_eq!(plan.operations[1..], ["ChangePrimaryKey(shop.items → code)"]);
    assert_eq!(plan.risk, Some(Destructive));
    assert!(w!(db.migrate(&tables)).is_err());
    let mut m = db.migrator();
    w!(m.auto_migrate_destructive(&tables)).unwrap_err(); // `note` is still in the old key
    test.sql(&alter("DROP CONSTRAINT \"by 'hand'\", ADD PRIMARY KEY (state, code)"));

    // A composite key is reported, not changed, and does not block the rest.
    let plan = w!(db.migrate(&tables)).unwrap();
    assert!(plan.unsupported[0].contains("primary key (code, state)"), "{plan}");
    assert!(w!(db.migrate(&tables)).unwrap().to_string().contains("hand-written"));
    let key = "SELECT count(*) FROM pg_index WHERE indrelid = 'shop.items'::regclass AND indisprimary AND indnatts = 2";
    assert_eq!(test.scalar(key), "1");
});

scenario!(drift_in_empty_tables_and_missing_sequences, |test, db| {
    test.sql(
        "CREATE SCHEMA shop;
         CREATE TABLE shop.items (id int PRIMARY KEY, code text, state text, note text NOT NULL);
         CREATE TABLE users (id int PRIMARY KEY, name text NOT NULL, age int)",
    );
    let mut m = db.migrator();
    let done = w!(m.auto_migrate_destructive(&[Item::table_def()])).unwrap();
    assert!(done.operations.contains(&"AddPrimaryKey(shop.items.code)".to_string()) || done.operations.contains(&"ChangePrimaryKey(shop.items → code)".to_string()), "{done}");
    assert!(w!(db.migrate(&[Item::table_def()])).unwrap().is_up_to_date());

    let seen = w!(db.migrate(&[User::table_def()])).unwrap();
    assert!(seen.is_up_to_date() && seen.unsupported[0].contains("no sequence"), "{seen}");
    // Such an operation cannot be executed by hand either.
    let op = MigrationOp::Unsupported { table_name: "t".into(), difference: "d".into() };
    let mut m = db.migrator();
    assert_eq!(w!(m.apply_destructive("x", &[op])).unwrap_err().kind(), ErrorKind::Migration);
});

scenario!(raw_sql_needs_its_own_authorization, |test, db| {
    test.sql("CREATE TABLE kept (x int); INSERT INTO kept VALUES (1)");
    let raw = MigrationOp::RawSql("/* tidy up */ DROP TABLE kept -- 'secret'".into());
    let typed = MigrationOp::DropColumn { table_name: "kept".into(), column_name: "x".into() };
    let bare = Migration::new(1, "tidy", vec![raw.clone(), typed]);

    for (list, missing) in [
        (bare.clone(), &["allow_raw_sql", "allow_destructive"][..]),
        (bare.clone().allow_destructive(), &["allow_raw_sql"]),
        (bare.clone().allow_raw_sql(), &["allow_destructive"]),
        (bare.clone().allow_destructive().non_transactional(), &["allow_raw_sql"]),
    ] {
        let mut m = db.migrator();
        let e = w!(m.run(&[list])).unwrap_err().to_string();
        for hint in ["allow_raw_sql", "allow_destructive"] {
            assert_eq!(e.contains(hint), missing.contains(&hint), "{e}");
        }
        assert_eq!(test.scalar("SELECT x FROM kept"), "1");
    }
    // A dry run lists it, marks it and changes nothing.
    let mut m = db.migrator();
    let plan = w!(m.dry_run(std::slice::from_ref(&bare))).unwrap();
    assert_eq!(plan.len(), 2);
    assert!(plan[0].is_raw_sql && !plan[0].authorized && plan[0].risk == MigrationRisk::Destructive);
    assert!(!plan[1].is_raw_sql);
    let line = plan[0].to_string();
    assert!(line.contains("[RAW SQL, not inspected]") && line.contains("NOT AUTHORIZED"), "{line}");
    assert!(!line.contains("secret"));
    assert_eq!(test.scalar("SELECT x FROM kept"), "1");

    // Undoing by raw SQL needs it too.
    let made = Migration::new(1, "make", vec![]).down(vec![raw]);
    let mut m = db.migrator();
    w!(m.run(std::slice::from_ref(&made))).unwrap();
    assert!(w!(m.rollback_last(std::slice::from_ref(&made))).unwrap_err().to_string().contains("allow_raw_sql"));
    assert_eq!(w!(m.rollback_last(&[made.allow_raw_sql()])).unwrap(), Some(1));
    assert_eq!(test.scalar("SELECT to_regclass('kept')::text"), "NULL");
});

#[derive(Debug, Entity)]
struct ServerStatement {
    id: i32,
    statement: String,
}

macro_rules! prepared_on_server {
    ($db:ident) => {
        w!($db.raw_query::<ServerStatement>("SELECT 1 AS id, statement FROM pg_prepared_statements ORDER BY 2", &[]))
            .unwrap()
            .into_iter()
            .map(|row| row.statement)
            // The driver prepares this very query, too.
            .filter(|sql| !sql.contains("pg_prepared_statements"))
            .collect::<Vec<_>>()
    };
}

scenario!(statements_are_reused_on_one_connection, |test, db| {
    w!(db.ensure_created(&[User::table_def()])).unwrap();
    let secret = "hunter2-value";
    for i in 0..3 {
        w!(db.set::<User>().add(&user(secret, Some(i)))).unwrap();
        assert_eq!(w!(db.set::<User>().query().where_eq("age", i).to_list()).unwrap().len(), 1);
    }
    let stats = db.client().statement_cache_stats();
    assert_eq!((stats.misses, stats.hits, stats.size), (2, 4, 2));
    let texts = prepared_on_server!(db);
    assert_eq!(texts.len(), 2, "{texts:?}");
    // Values are bound, so they are not part of what is cached.
    assert!(!texts.concat().contains(secret));

    // Another connection starts from nothing.
    let mut other = w!(Db::connect_with(&test.config)).unwrap();
    assert_eq!(prepared_on_server!(other).len(), 0);
    w!(other.set::<User>().count()).unwrap();
    assert_eq!(other.client().statement_cache_stats().misses, 1);

    // Types belong to the text: another cast is another statement.
    for (sql, id) in [("id = $1::int8::int4", &1i64 as &(dyn rustorm::tokio_postgres::types::ToSql + Sync)), ("id = $1::int4", &1i32)] {
        for _ in 0..2 {
            let found = w!(db.raw_query::<User>(&format!("SELECT * FROM users WHERE {sql}"), &[id]));
            assert_eq!(found.unwrap().len(), 1);
        }
    }
    let after = db.client().statement_cache_stats();
    assert_eq!((after.misses - stats.misses, after.hits - stats.hits), (2, 2));
    // Raw SQL without parameters has its values in the text and is not kept.
    w!(db.raw_execute("UPDATE users SET name = 'hunter3-value'", &[])).unwrap();
    assert_eq!(db.client().statement_cache_stats().size, 4);
});

scenario!(the_statement_cache_is_bounded_and_optional, |test, db| {
    w!(db.ensure_created(&[User::table_def()])).unwrap();
    let mut small = w!(Db::connect_with(&test.config.clone().statement_cache(3))).unwrap();
    for n in 1..=10 {
        // Every number of conditions is a statement of its own; the length of a list is not.
        let text = vec!["age > $1"; n].join(" AND ");
        w!(small.raw_query::<User>(&format!("SELECT * FROM users WHERE {text}"), &[&1])).unwrap();
        w!(small.set::<User>().count()).unwrap();
        assert!(small.client().statement_cache_stats().size <= 3);
    }
    let stats = small.client().statement_cache_stats();
    // The one in constant use was never the least recently used.
    assert_eq!((stats.misses, stats.hits, stats.evictions, stats.size), (11, 9, 8, 3));
    assert_eq!(prepared_on_server!(small).len(), 3);

    let mut off = w!(Db::connect_with(&test.config.clone().statement_cache(0))).unwrap();
    for _ in 0..3 {
        w!(off.set::<User>().count()).unwrap();
    }
    assert_eq!(off.client().statement_cache_stats(), Default::default());
    assert_eq!(prepared_on_server!(off).len(), 0);
});

scenario!(outdated_statements_are_replaced, |test, db| {
    w!(db.ensure_created(&[User::table_def()])).unwrap();
    w!(db.set::<User>().add(&user("ann", Some(1)))).unwrap();
    macro_rules! ann { ($db:expr) => { w!($db.set::<User>().query().where_eq("name", "ann").single()) }; }
    ann!(db).unwrap();

    // Someone else changes a column's type: the old plan has another result.
    test.sql("ALTER TABLE users ALTER name TYPE varchar(50)");
    assert_eq!(ann!(db).unwrap().name, "ann");
    assert_eq!(db.client().statement_cache_stats().invalidations, 1);
    ann!(db).unwrap();
    assert_eq!(db.client().statement_cache_stats().invalidations, 1);

    // Inside a transaction the server has already aborted it; running it again helps.
    test.sql("ALTER TABLE users ALTER name TYPE text");
    let mut tx = w!(db.begin_transaction()).unwrap();
    let e = ann!(tx).unwrap_err();
    assert!(e.is_retryable_transaction() && e.sqlstate() == Some("0A000"), "{e}");
    w!(tx.rollback()).unwrap();
    let mut tx = w!(db.begin_transaction()).unwrap();
    ann!(tx).unwrap();
    w!(tx.commit()).unwrap();

    // The application throws all of them away.
    for sql in ["DEALLOCATE ALL", "DISCARD ALL"] {
        w!(db.raw_execute(sql, &[])).unwrap();
        ann!(db).unwrap();
    }
    // Writes are not repeated by this: one call, one row.
    let count = "SELECT count(*) FROM users";
    w!(db.raw_execute("DEALLOCATE ALL", &[])).unwrap();
    w!(db.set::<User>().add(&user("bob", None))).unwrap();
    assert_eq!(test.scalar(count), "2");

    // A failure from inside a running function is not mistaken for that.
    test.sql(
        "CREATE SEQUENCE calls;
         CREATE FUNCTION f(int) RETURNS int LANGUAGE plpgsql AS
         $$ BEGIN PERFORM nextval('calls'); RAISE EXCEPTION USING ERRCODE = '26000'; END $$",
    );
    for _ in 0..2 {
        w!(db.raw_execute("SELECT f($1)", &[&1])).unwrap_err();
    }
    assert_eq!(test.scalar("SELECT last_value FROM calls"), "2");
});

scenario!(statements_follow_session_settings_and_rollbacks, |test, db| {
    test.sql(
        "CREATE SCHEMA one; CREATE SCHEMA two;
         CREATE TABLE one.users (id serial PRIMARY KEY, name text NOT NULL, age int);
         CREATE TABLE two.users (LIKE one.users INCLUDING ALL);
         INSERT INTO one.users(name) VALUES ('one'); INSERT INTO two.users(name) VALUES ('two')",
    );
    macro_rules! name { () => { w!(db.set::<User>().query().order_by("id").first()).unwrap().unwrap().name }; }
    for schema in ["one", "two", "one"] {
        w!(db.raw_execute(&format!("SET search_path = {schema}"), &[])).unwrap();
        assert_eq!(name!(), schema);
    }
    w!(db.raw_execute("RESET ALL", &[])).unwrap();
    assert!(w!(db.set::<User>().count()).is_err()); // neither is in the default path
    // A role is checked at every execution, not only when preparing.
    w!(db.raw_execute("SET search_path = one", &[])).unwrap();
    let role = format!("{}_role", test.config.database);
    test.sql(&format!("CREATE ROLE {role}; GRANT USAGE ON SCHEMA one TO {role}"));
    assert_eq!(name!(), "one");
    w!(db.raw_execute(&format!("SET ROLE {role}"), &[])).unwrap();
    let denied = w!(db.set::<User>().query().order_by("id").first()).unwrap_err();
    assert_eq!(denied.sqlstate(), Some("42501"));
    w!(db.raw_execute("RESET ROLE", &[])).unwrap();
    test.sql(&format!("DROP OWNED BY {role}; DROP ROLE {role}"));

    // Prepared for a table that a rollback then takes away, and that returns changed.
    w!(db.raw_execute("SET search_path = public", &[])).unwrap();
    let mut tx = w!(db.begin_transaction()).unwrap();
    w!(tx.raw_execute("CREATE TABLE users (id serial PRIMARY KEY, name varchar(9) NOT NULL, age int)", &[])).unwrap();
    w!(tx.set::<User>().add(&user("gone", None))).unwrap();
    assert_eq!(w!(tx.set::<User>().count()).unwrap(), 1);
    w!(tx.rollback()).unwrap();
    assert_eq!(w!(db.set::<User>().count()).unwrap_err().sqlstate(), Some("42P01"));
    w!(db.migrate(&[User::table_def()])).unwrap();
    assert_eq!(w!(db.set::<User>().count()).unwrap(), 0);
    w!(db.set::<User>().add(&user("a name of more than nine letters", None))).unwrap();
    assert_eq!(name!().len(), 32);
});

// Finding R-4 of the review: `SELECT 1; COMMIT` could fail before COMMIT was reached with an
// error other than "transaction is aborted", and the block stayed open on the connection.
scenario!(a_failed_commit_never_leaves_the_block_open, |test, db| {
    w!(db.ensure_created(&[User::table_def()])).unwrap();
    let proxy = common::Proxy::start(&test.config, Some((b"SELECT 1; COMMIT", b"SELECT x; COMMIT")));
    let config = proxy.config(&test.config);
    let mut db = w!(Db::connect_with(&config)).unwrap();
    let mut tx = w!(db.begin_transaction()).unwrap();
    w!(tx.set::<User>().add(&user("lost", None))).unwrap();
    let e = w!(tx.commit()).unwrap_err();
    assert_eq!(e.sqlstate(), Some("42703"));
    // Without the correction this statement fails with 25P02.
    w!(db.set::<User>().add(&user("kept", None))).unwrap();
    assert_eq!(test.scalar("SELECT string_agg(name, ',') FROM users"), "kept");
});

scenario!(session_timeouts_come_from_the_configuration, |test, db| {
    w!(db.ensure_created(&[User::table_def()])).unwrap();
    let config = test.config.clone().statement_timeout(Duration::from_millis(150)).lock_timeout(Duration::from_millis(50));
    let mut limited = w!(Db::connect_with(&config)).unwrap();
    for _ in 0..2 {
        let e = w!(limited.raw_execute("SELECT pg_sleep(5)", &[])).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::QueryCanceled);
        // They are the session's defaults, so a reset does not remove them.
        w!(limited.raw_execute("RESET ALL", &[])).unwrap();
    }
    let mut tx = w!(db.begin_transaction()).unwrap();
    w!(tx.raw_execute("LOCK users", &[])).unwrap();
    assert_eq!(w!(limited.set::<User>().count()).unwrap_err().kind(), ErrorKind::LockNotAvailable);
    w!(tx.rollback()).unwrap();
    w!(limited.set::<User>().count()).unwrap();
});
