//! The ledger's schema, as an ordered list of migrations. Migration `n` takes
//! the database from `PRAGMA user_version = n` to `n + 1`; the version is the
//! list's length. A migration is SQL run inside one transaction, and it is
//! never edited once it has shipped: a change is a new file at the end. The
//! files are the JavaScript's strings byte for byte (a test there holds them
//! equal while both exist), and each is pinned here by its SHA-256. What SQL
//! cannot do of a migration is done in the same transaction, after it
//! ([`after`]).

use rusqlite::Connection;
use serde_json::json;

use crate::model::LedgerError;

pub const MIGRATIONS: [&str; 54] = [
    include_str!("../migrations/0001.sql"),
    include_str!("../migrations/0002.sql"),
    include_str!("../migrations/0003.sql"),
    include_str!("../migrations/0004.sql"),
    include_str!("../migrations/0005.sql"),
    include_str!("../migrations/0006.sql"),
    include_str!("../migrations/0007.sql"),
    include_str!("../migrations/0008.sql"),
    include_str!("../migrations/0009.sql"),
    include_str!("../migrations/0010.sql"),
    include_str!("../migrations/0011.sql"),
    include_str!("../migrations/0012.sql"),
    include_str!("../migrations/0013.sql"),
    include_str!("../migrations/0014.sql"),
    include_str!("../migrations/0015.sql"),
    include_str!("../migrations/0016.sql"),
    include_str!("../migrations/0017.sql"),
    include_str!("../migrations/0018.sql"),
    include_str!("../migrations/0019.sql"),
    include_str!("../migrations/0020.sql"),
    include_str!("../migrations/0021.sql"),
    include_str!("../migrations/0022.sql"),
    include_str!("../migrations/0023.sql"),
    include_str!("../migrations/0024.sql"),
    include_str!("../migrations/0025.sql"),
    include_str!("../migrations/0026.sql"),
    include_str!("../migrations/0027.sql"),
    include_str!("../migrations/0028.sql"),
    include_str!("../migrations/0029.sql"),
    include_str!("../migrations/0030.sql"),
    include_str!("../migrations/0031.sql"),
    include_str!("../migrations/0032.sql"),
    include_str!("../migrations/0033.sql"),
    include_str!("../migrations/0034.sql"),
    include_str!("../migrations/0035.sql"),
    include_str!("../migrations/0036.sql"),
    include_str!("../migrations/0037.sql"),
    include_str!("../migrations/0038.sql"),
    include_str!("../migrations/0039.sql"),
    include_str!("../migrations/0040.sql"),
    include_str!("../migrations/0041.sql"),
    include_str!("../migrations/0042.sql"),
    include_str!("../migrations/0043.sql"),
    include_str!("../migrations/0044.sql"),
    include_str!("../migrations/0045.sql"),
    include_str!("../migrations/0046.sql"),
    include_str!("../migrations/0047.sql"),
    include_str!("../migrations/0048.sql"),
    include_str!("../migrations/0049.sql"),
    include_str!("../migrations/0050.sql"),
    include_str!("../migrations/0051.sql"),
    include_str!("../migrations/0052.sql"),
    include_str!("../migrations/0053.sql"),
    include_str!("../migrations/0054.sql"),
];

pub const SCHEMA_VERSION: usize = MIGRATIONS.len();

/// Takes a ledger from the version it was written at to the last of
/// `migrations` (this build's, or the first few for an earlier one); a
/// newer ledger is refused.
pub fn migrate(db: &Connection, migrations: &[&str]) -> Result<(), LedgerError> {
    let known = migrations.len();
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version > known as i64 {
        return Err(LedgerError::refused_with(
            "ledger-newer",
            format!(
                "this home was written by a newer ConsensFlow (schema {version}; this build knows {known})"
            ),
            409,
        ));
    }
    if version == known as i64 {
        return Ok(());
    }
    // A migration may rebuild a table others refer to; with foreign keys on,
    // dropping it would cascade through them. Off for the migrations, every
    // reference checked before each one commits, then on again: a start
    // refused here leaves the version as it was, so the next start checks too.
    db.execute_batch("PRAGMA foreign_keys = OFF")?;
    let migrated = (|| {
        let start = usize::try_from(version).unwrap_or(0);
        for (from, migration) in migrations.iter().enumerate().skip(start) {
            db.execute_batch("BEGIN IMMEDIATE")?;
            let step = (|| {
                db.execute_batch(migration)?;
                after(db, from + 1)?;
                db.execute_batch(&format!("PRAGMA user_version = {}", from + 1))?;
                let broken = db
                    .prepare("PRAGMA foreign_key_check")?
                    .query_map([], |row| {
                        Ok(json!({
                            "table": row.get::<_, String>(0)?,
                            "rowid": row.get::<_, Option<i64>>(1)?,
                            "parent": row.get::<_, String>(2)?,
                            "fkid": row.get::<_, i64>(3)?,
                        }))
                    })?
                    .next()
                    .transpose()?;
                if let Some(first) = broken {
                    return Err(LedgerError::refused_with(
                        "ledger-broken",
                        format!("the ledger's references do not hold after migration: {first}"),
                        500,
                    ));
                }
                db.execute_batch("COMMIT")?;
                Ok(())
            })();
            if let Err(cause) = step {
                return Err(crate::rollback::said(cause, crate::rollback::roll_back(db)));
            }
        }
        Ok(())
    })();
    let restored = db.execute_batch("PRAGMA foreign_keys = ON");
    match (migrated, restored) {
        (Err(first), Err(cause)) => Err(LedgerError::AlsoFailed {
            first: Box::new(first),
            what: "putting the foreign keys back on",
            cause,
        }),
        (Err(first), Ok(())) => Err(first),
        (Ok(()), restored) => Ok(restored?),
    }
}

/// What the migration to `version` does past its SQL: 0020 writes the head of
/// each item copied before it (what the history viewer reads of it besides its
/// text, its time kept as a store keeps one), splits the long ones into the
/// parts its table keeps, which needs each text read once, whole, where SQL's
/// own functions would read it once a part; and brings within their ceilings
/// the native sessions, harnesses, agents and times an older build wrote past
/// them, measured in bytes and cut at a character, which SQL's `length()` and
/// `substr()` count only to a NUL. 0031 names every member of a ready-made agent by its
/// model, which needs a handle made of words SQL cannot make ([`crate::handles`]); 0033
/// names every member with a model by the model's id.
fn after(db: &Connection, version: usize) -> Result<(), LedgerError> {
    if version == 20 {
        crate::conversations::head_copied(db)?;
        crate::conversations::split_copied(db)?;
        crate::conversations::cut_sessions(db)?;
        crate::conversations::fields_within(db)?;
    }
    if version == 31 {
        crate::saved_agents::import_saved_agents(db)?;
        crate::handles::name_members_by_model(db)?;
    }
    if version == 33 {
        crate::handles::name_members_by_id(db)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(db: &Connection) -> i64 {
        db.query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn keeps_each_migration_byte_for_byte_as_it_shipped() {
        use sha2::{Digest, Sha256};
        const SHIPPED: [&str; 54] = [
            "51006450d3168c24b6a42ce41afdcf525994957ea22161b4a82f12bf26b65c01",
            "2c6ed236d1829599fbb378164b0c830893fac89eb9780f634688f9ca40f7f0f0",
            "14165bc20e6cb9d4c3c46a81bee45a95b4962ab759f4622aa1cebb8f8edc1ff2",
            "bcf20988ca6813437fb9e83155f6dabc2fcd36be8fed3e9680a420a5b4f9b974",
            "460d600e2a91f2b6b91855e02fb8cedc5db9825a1b922c26f96c44004760448c",
            "fd2a23c5ecc49ba4e397fd1decd7c6a7abe48bb57fb06f32b343540784b493b2",
            "b24997aa7d26552e08b5c4c66b836887d5ed9a2d0cc258130682c0840fcf36bf",
            "fe0ea090c22f838f2f77721fc54e3afcef9be9e47ff8fe7ba65b9eaf20663cd2",
            "402f0727daed5d35470d24d44169cb0187ad0afa50d51aa46e1df6d379f9c6a5",
            "ed27219b667184f2552284e38242ac8ea8060f61746edc876a63781e13f74a28",
            "76dbc67a043e337b4ffc5fe46fa66c0e236bcc9ef303156e2d1135c8bd481922",
            "c4ced88caabcffd814cf52bb08ba5d66b87f045b8a3a3e95fc06fd1865c1a43c",
            "3560dfbddc3c8b964a34aa6a0d4ba1a44ad9735bd1bb5dd008b29f4bd8457ecd",
            "f0b9d5ff4307d9562ca205393a54f52cf89f8f5dc4e3220263202449c3e378e9",
            "b6e06fd1253fdb1b7247c404182ae999e01761533c67240f4d697852ae4e03d8",
            "33053c05edf05fb28fdfed70def7dd9a93d28763f1b444651d24beeba1654352",
            "d73267cfa36e7769831bc565137149029fdc90c32342e6438816e01db5c68c63",
            "63715a099a8464bb97a304c1c7623cada58ade9effb5418625d6df27da26f2b1",
            "86c4416dc0bdbd3b84dbd1331bc547f7532a7dd07a3f01e216618f7973501c6f",
            "48abbcf53e6f7360c0fff369b95b8173117294918ecd069405f039ef4ca024ec",
            "72820f35468b10169b5d0aa2eb9d7bfe7c9371eaf3b86170de02288694fedee0",
            "5fff27067cb3132252c5c8bfbb944b467fa87cca69c9cfabc8078753d24c323e",
            "f95d1dfffd7f5285414c1a55f825c8ea1bb5f360204fc79f4afdaa12b9a6e5d7",
            "a1f2833e8d267ce1c97290edde8f5ece4f1083bc67309ef28f2263b7d0ee97ab",
            "3109382f4105ca282475cd2c61959b6dbc2409a63e35fdf97f4787c06127572c",
            "0332445c37a381d105d9f3d4563476039f68122bb59721e47388df545b4d5ad1",
            "40c33635e8d295fd3e4627945039d738fec8f388cee41a4586ff4f7db1eb4e8e",
            "31301910ef2d690f1a505af6b238fce655119196717215c4eb648ec60f2f3b67",
            "62b85e52ff13bb47d900b48629ca79be159622665d66e2a1a0931e8c7e0f87a9",
            "2a187d9caae6a081baac4f401cd45c976f1ec2b015c249b2f3df83d6a1462cad",
            "63a67f0a6c3a32d0899abe87eb09c3417e732b063ac2be4fcc64e28dc82aefcc",
            "e2f198e8ebb4711a7b9ab5191caf31af81e396a5ab0239612d5c259a0e67d96f",
            "ebe5513f98819c8e3ae9d12c0a7fdf6c6d7a8663cb8e4a7a2d84ba11099f5acf",
            "8d9ec8a1c0f6ce15f70d6feb72d39de99b76fd247c0170bf5aa0af3616b57143",
            "363f49e1e6d210167cbe4e5abe1a743b0f28f0b4feeeff4fa5923ac6843dfd43",
            "6da3b1bc220242d7418a278b6b3b0e9a15da49b0201aaac9a1c4583dd63b86f9",
            "9dcc1811704e2896d73cd57bed4055bbb2b2e72b4b5659e05c2048b2660469de",
            "d953ad8695210e5fc1dc1a3d8daed930dea1a33b8dbc8068d91465dbeced7834",
            "7241b760749577c7d593fe3d1cafbcf531154077677773cb5f668071dcf2cd64",
            "ca746d13fb0c18178ae8a2d4132bd782c73cc849f59b27bf66c452a95da22bcd",
            "5474b8f792571bdeb9d878e007c7f6bea77302631426f7fb5f8ad40ab2b0df59",
            "6dc804588d6b156b184773d4ed178827880749f4ad1e47380a2006407b796bc3",
            "1cf8ebe2c486a4327f449110753c1e4d3eea6d56cb99f77f214a1c90f0ec0fe6",
            "7eb6abb166c8dc0e37ed5f7fb978343abb2fab804aea2b53f142380bd89dc0a8",
            "a733637c0a5acbda6529cd096eda2031e220c367883ff7cf2a5ee2bb834c2122",
            "bac6231d6dee99aff8f1ca06f9a58fe2a4041d9c610b04b91438271d3384c823",
            "4b2ed94816eebc76a0a722d9b1ff28ae0142aa9d35dc0f030a81cae751059372",
            "9acc8365002017f9a4ba292467847f4115f9776ad06e41f4772d6cebfd16d93f",
            "4cd376483608f87b752b593c61e22608716e3f83705e548d857f0e0459bd4c1f",
            "a8d8b98ff7cbc6d1d9bba6a45eec7e32045ac940a77f3825c0144d5623fa81b8",
            "8508bbf126b901f43c71078cc51b4c68c11d2af881d743b15a03e8323512c8b3",
            "a9b342b5c47a4e61c69fba734f91c1f2b48b681cac50b1f0b91947640800c7f2",
            "885cf4da9846c88648294c3a19cb4c554a39565a83cd8c02919a0a742bfb229c",
            "38c87743f66c4d46da40f5bacfafe996eb9e539b24f006a6be20cc9c008ea71b",
        ];
        // A migration added with no hash would pass by the zip below unpinned.
        assert_eq!(
            SHIPPED.len(),
            MIGRATIONS.len(),
            "each migration is pinned by its hash: pin migration {}",
            SHIPPED.len() + 1
        );
        for (at, (sql, shipped)) in MIGRATIONS.iter().zip(SHIPPED).enumerate() {
            let hash: String = Sha256::digest(sql.as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            assert_eq!(
                hash,
                shipped,
                "migration {} changed after it shipped: add a new one instead",
                at + 1
            );
        }
    }

    /// The ledger applies its migrations by their place in [`MIGRATIONS`], not by their
    /// files' names, so each place must hold the file of its number, and the folder no
    /// file the list leaves out (Calliope's look at the Devin arrival branch, T-275: a
    /// branch's 0023 at place 21 would have been recorded as version 21, and Resume after
    /// Close's 0021 never run). Two branches that each add a migration meet here.
    #[test]
    fn each_migration_is_the_file_of_its_place_and_the_folder_holds_no_other() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        for (at, sql) in MIGRATIONS.iter().enumerate() {
            let name = format!("{:04}.sql", at + 1);
            let file = std::fs::read_to_string(folder.join(&name))
                .unwrap_or_else(|failed| panic!("place {} has no {name}: {failed}", at + 1));
            assert_eq!(*sql, file, "place {} of MIGRATIONS is not {name}", at + 1);
        }
        let files = std::fs::read_dir(&folder)
            .unwrap()
            .filter(|entry| {
                entry
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".sql")
            })
            .count();
        assert_eq!(
            files, SCHEMA_VERSION,
            "the folder's migrations and the list's"
        );
    }

    /// What each migration takes out of the schema, as the migrations themselves do it: a
    /// column of a table that is there before and after, or a whole table, by the number of the
    /// migration. The updater smoke does not take a column gone from a ledger it kept for a loss
    /// where this list says a migration took it out on purpose (`migrations/dropped.json`,
    /// T-1338), so the list is held to the migrations both ways: a migration that drops what
    /// the list does not name, and a name that no migration drops, each fail here.
    #[test]
    fn the_list_of_what_the_migrations_drop_is_what_they_drop() {
        use std::collections::BTreeMap;

        fn schema(db: &Connection) -> BTreeMap<String, Vec<String>> {
            let tables: Vec<String> = db
                .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            tables
                .into_iter()
                .map(|table| {
                    let columns = db
                        .prepare(&format!("PRAGMA table_info(\"{table}\")"))
                        .unwrap()
                        .query_map([], |row| row.get::<_, String>(1))
                        .unwrap()
                        .collect::<Result<_, _>>()
                        .unwrap();
                    (table, columns)
                })
                .collect()
        }

        let db = Connection::open_in_memory().unwrap();
        let mut seen: Vec<(u64, String, Option<String>)> = Vec::new();
        let mut added: BTreeMap<(u64, String), Vec<String>> = BTreeMap::new();
        let mut before = schema(&db);
        for number in 1..=MIGRATIONS.len() {
            migrate(&db, &MIGRATIONS[..number]).unwrap();
            let now = schema(&db);
            let number = number as u64;
            for (table, was) in &before {
                match now.get(table) {
                    None => seen.push((number, table.clone(), None)),
                    Some(is) => {
                        for column in was.iter().filter(|column| !is.contains(column)) {
                            seen.push((number, table.clone(), Some(column.clone())));
                            let new = is.iter().filter(|column| !was.contains(column)).cloned();
                            added.insert((number, table.clone()), new.collect());
                        }
                    }
                }
            }
            before = now;
        }
        let listed: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../migrations/dropped.json")).unwrap();
        let mut named: Vec<(u64, String, Option<String>)> = Vec::new();
        for entry in &listed {
            let text = |key: &str| entry.get(key).and_then(|value| value.as_str());
            let number = entry["migration"].as_u64().expect("the migration's number");
            let table = text("table").expect("the table").to_string();
            let column = text("column").map(str::to_string);
            assert!(
                text("why").is_some_and(|why| !why.trim().is_empty()),
                "migration {number} drops {table}.{column:?} and does not say why"
            );
            if let Some(new) = text("renamed_to") {
                assert!(
                    added
                        .get(&(number, table.clone()))
                        .is_some_and(|added| added.iter().any(|column| column == new)),
                    "migration {number} does not add {table}.{new}, which {table}.{column:?} was renamed to"
                );
            }
            named.push((number, table, column));
        }
        seen.sort();
        named.sort();
        assert_eq!(
            named, seen,
            "migrations/dropped.json names what the migrations drop (migration, table, column), and nothing else"
        );
    }

    #[test]
    fn makes_a_new_ledger_at_the_current_version_and_a_current_one_is_left_alone() {
        let db = Connection::open_in_memory().unwrap();
        migrate(&db, &MIGRATIONS).unwrap();
        assert_eq!(version(&db), SCHEMA_VERSION as i64);
        migrate(&db, &MIGRATIONS).unwrap();
        assert_eq!(version(&db), SCHEMA_VERSION as i64);
    }

    #[test]
    fn refuses_a_ledger_a_newer_build_wrote() {
        let db = Connection::open_in_memory().unwrap();
        migrate(&db, &MIGRATIONS[..6]).unwrap();
        let refused = migrate(&db, &MIGRATIONS[..5]).unwrap_err();
        assert_eq!(
            (refused.code(), refused.to_string()),
            (
                Some("ledger-newer"),
                "this home was written by a newer ConsensFlow (schema 6; this build knows 5)"
                    .into()
            )
        );
    }

    #[test]
    fn keeps_a_migration_that_leaves_a_reference_dangling_from_counting() {
        let db = Connection::open_in_memory().unwrap();
        let first = "CREATE TABLE parent (id INTEGER PRIMARY KEY);
                     CREATE TABLE child (id INTEGER PRIMARY KEY, parent_id INTEGER REFERENCES parent (id));";
        let dangling = "INSERT INTO child (id, parent_id) VALUES (1, 7);";
        let refused = migrate(&db, &[first, dangling]).unwrap_err();
        assert_eq!(
            (refused.code(), refused.to_string()),
            (
                Some("ledger-broken"),
                r#"the ledger's references do not hold after migration: {"table":"child","rowid":1,"parent":"parent","fkid":0}"#.into()
            )
        );
        assert_eq!(version(&db), 1, "the next start checks again");
        let rows: i64 = db
            .query_row("SELECT COUNT(*) FROM child", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 0, "the broken migration wrote nothing");
        let on: i64 = db
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .unwrap();
        assert_eq!(on, 1, "foreign keys are on again");
    }
}
