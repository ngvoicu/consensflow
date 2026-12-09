//! A project's kept copies from the page (leads step 24a, `[LEAD-38]`): `copies.list` reads the
//! ledger alone and wakes nothing; `copy.look` wakes nothing; `copy.remove` refuses any body
//! with a `force` before it reads anything, and a refusal writes nothing; `project.build_folders`
//! takes a list of strings only and refuses a bad one whole. Git's own work is proven in the
//! engine's tests (`copies_remove`).

use super::members::{staffing, Staffing};
use super::*;

impl Staffing {
    fn sql(&self, sql: &str) {
        self.rig
            .kit
            .ledger
            .borrow()
            .sqlite()
            .execute(sql, [])
            .unwrap();
    }

    fn counted(&self, sql: &str) -> i64 {
        self.rig
            .kit
            .ledger
            .borrow()
            .sqlite()
            .query_row(sql, [], |row| row.get(0))
            .unwrap()
    }

    /// A feature of the chief's with a copy named at `folder` on `cf/T-<n>`: its copy's id.
    fn kept(&self, folder: &str) -> (i64, i64) {
        let number = self
            .rig
            .kit
            .give(self.project, "chief", "A feature")
            .task
            .number;
        let copy = cf_ledger::testing::make_feature(
            &self.rig.kit.ledger.borrow(),
            self.project,
            number,
            true,
        )
        .unwrap();
        self.sql(&format!(
            "UPDATE copy SET folder = '{folder}', branch = 'cf/T-{number}' WHERE id = {copy}"
        ));
        (number, copy)
    }

    /// What a refusal must not have written: copy rows changed and events of copies.
    fn copy_writes(&self) -> (i64, i64) {
        (
            self.counted("SELECT COUNT(*) FROM copy WHERE busy IS NOT NULL OR removed_at IS NOT NULL"),
            self.counted("SELECT COUNT(*) FROM event WHERE kind LIKE 'copy.%' OR kind = 'project.build_folders'"),
        )
    }
}

#[tokio::test]
async fn copies_list_reads_the_ledger_a_page_at_a_time_and_wakes_nothing() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let empty = staffing
                .driven("copies.list", json!({ "project": staffing.project }))
                .await;
            assert_eq!(
                empty,
                json!({ "ok": true, "copies": [], "total": 0 }),
                "{empty}"
            );
            let (number, copy) = staffing.kept("/nowhere/T-x");
            let kicks = staffing.rig.kicks.get();
            let listed = staffing
                .driven(
                    "copies.list",
                    json!({ "project": staffing.project, "after": null }),
                )
                .await;
            assert_eq!(listed["ok"], true, "{listed}");
            assert_eq!(listed["total"], 1);
            assert_eq!(listed["copies"][0]["id"], copy);
            assert_eq!(listed["copies"][0]["task"], number);
            assert_eq!(listed["copies"][0]["branch"], format!("cf/T-{number}"));
            let after = staffing
                .driven(
                    "copies.list",
                    json!({ "project": staffing.project, "after": copy }),
                )
                .await;
            assert_eq!(after["copies"], json!([]), "{after}");
            for (body, error) in [
                (
                    json!({ "project": "one" }),
                    "project is a whole number, not one",
                ),
                (
                    json!({ "project": staffing.project, "after": "x" }),
                    "after is a whole number, not x",
                ),
                (json!({ "project": 999 }), "no project 999"),
            ] {
                let refused = staffing.driven("copies.list", body.clone()).await;
                assert_eq!(refused, json!({ "ok": false, "error": error }), "{body}");
            }
            assert_eq!(staffing.rig.kicks.get(), kicks, "a read wakes nothing");
            assert_eq!(staffing.copy_writes(), (0, 0));
        })
        .await;
}

#[tokio::test]
async fn copy_remove_takes_no_force_and_a_refusal_writes_nothing() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let (number, copy) = staffing.kept("/nowhere/T-x");
            let kicks = staffing.rig.kicks.get();
            let force = "copy.remove takes no force: ConsensFlow removes a copy only where git does unforced";
            for body in [
                json!({ "project": staffing.project, "copy": copy, "force": true }),
                json!({ "project": staffing.project, "copy": copy, "force": false }),
                json!({ "project": staffing.project, "copy": copy, "force": null }),
                // Refused before anything is read: not even the project.
                json!({ "project": "none", "force": true }),
            ] {
                let refused = staffing.driven("copy.remove", body.clone()).await;
                assert_eq!(refused, json!({ "ok": false, "error": force }), "{body}");
            }
            // Its feature is open: the ledger's refusal, before any git.
            let in_use = staffing
                .rig
                .kit
                .ledger
                .borrow()
                .remove_refusals(staffing.project, copy)
                .unwrap()
                .first()
                .map_or_else(|| format!("T-{number} refuses nothing"), ToString::to_string);
            for (body, error) in [
                (json!({ "project": staffing.project }), "copy is a whole number, not undefined".to_owned()),
                (json!({ "project": staffing.project, "copy": 999 }), "no copy 999".to_owned()),
                (json!({ "project": 999, "copy": copy }), "no project 999".to_owned()),
                (json!({ "project": staffing.project, "copy": copy }), in_use),
            ] {
                let refused = staffing.driven("copy.remove", body.clone()).await;
                assert_eq!(refused, json!({ "ok": false, "error": error }), "{body}");
            }
            assert_eq!(staffing.rig.kicks.get(), kicks, "a refusal wakes nothing");
            assert_eq!(staffing.copy_writes(), (0, 0));
            let look = staffing
                .driven("copy.look", json!({ "project": staffing.project, "copy": 999 }))
                .await;
            assert_eq!(look, json!({ "ok": false, "error": "no copy 999" }));
            assert_eq!(staffing.rig.kicks.get(), kicks, "a look wakes nothing");
        })
        .await;
}

#[tokio::test]
async fn project_build_folders_takes_a_list_of_folders_inside_the_project_or_nothing() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let set = staffing
                .driven(
                    "project.build_folders",
                    json!({ "project": staffing.project, "folders": [" target", "app\\dist/", "target"] }),
                )
                .await;
            assert_eq!(set["ok"], true, "{set}");
            assert_eq!(set["project"]["copies"]["buildFolders"], json!(["target", "app/dist"]), "{set}");
            let shape = "folders is a list of the build folders' paths, each a string";
            for (folders, error) in [
                (json!(null), shape.to_owned()),
                (json!("target"), shape.to_owned()),
                (json!([1]), shape.to_owned()),
                (
                    json!(["ok", "../out"]),
                    "\"../out\" is not a folder inside the project: it steps out of, or around, the project's folder".to_owned(),
                ),
                (
                    json!(["./app"]),
                    "\"./app\" is not a folder inside the project: it steps out of, or around, the project's folder".to_owned(),
                ),
                (
                    json!([".git"]),
                    "\".git\" is not a folder inside the project: git's own folder is never freed".to_owned(),
                ),
            ] {
                let refused = staffing
                    .driven(
                        "project.build_folders",
                        json!({ "project": staffing.project, "folders": folders }),
                    )
                    .await;
                assert_eq!(refused, json!({ "ok": false, "error": error }), "{folders}");
            }
            let now = staffing.counted(
                "SELECT COUNT(*) FROM project WHERE build_folders = '[\"target\",\"app/dist\"]'",
            );
            assert_eq!(now, 1, "a refusal writes nothing");
            let cleared = staffing
                .driven(
                    "project.build_folders",
                    json!({ "project": staffing.project, "folders": [] }),
                )
                .await;
            // Copies off and no folder named: the view holds no `copies` at all.
            assert_eq!(cleared["ok"], true, "{cleared}");
            assert_eq!(cleared["project"].get("copies"), None, "{cleared}");
            assert_eq!(staffing.counted("SELECT COUNT(*) FROM project WHERE build_folders = '[]'"), 1);
        })
        .await;
}
