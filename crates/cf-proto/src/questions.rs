//! A question a harness's question tool puts to the chief through the
//! board (`POST /api/questions`), and the chief's answer as the API gives it
//! back.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What `cf ask` tells its window after the question's id and the one asked ("m-5 asked
/// @chief. …"): the answer is a message, so the turn ends here. The engine reads a turn
/// whose last tool output has it as one that ended on its question (`cf-engine`'s
/// `turn_end::while_asking`, T-1204), so it is written here, where `cf` and the engine
/// both have it.
pub const ASKED_THEN_END_THE_TURN: &str = "The answer arrives as a message; end your turn now.";

/// What a question of fact says under its words, in the window it was pasted into and in `cf
/// inbox read` alike (design `leads`, section 8): who asks (`from`, `@lead-1`), that it asks a
/// fact as one who reads the project's evidence, that it changes nothing of the worker's task,
/// and how to answer it (`cf`, the window's own word for its command). The turn it begins is
/// the asker's: the board reads nothing written in it as the task's work or result.
pub fn fact_footer(from: &str, id: i64, cf: &str) -> String {
    format!(
        "\n\nA question of fact from {from}, who reads the project's evidence. It changes nothing of your task: who gave it, what it asks and where your result goes stay as they are. Answer it in your shell: {cf} answer m-{id} \"…\", then end this turn. Nothing else you write in this turn is read as your task's work or result; go on with the task in your next turn."
    )
}

/// The field of a question request that says when its asking process began, in
/// milliseconds since the epoch on the machine's own clock. `cf ask`, `cf hook`
/// and the Codex broker stamp it, and the ledger binds the question to the
/// holding its window had at that moment.
pub const ASKED_AT: &str = "askedAt";

/// One question in the board's shape. Its texts are what the harness gave,
/// passed through as they came; one it did not give is left out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Question {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header: Option<Value>,
    pub options: Vec<Choice>,
    /// Whether more than one option may be picked.
    pub multiple: bool,
}

impl Question {
    /// A harness's question (`question`, `header`, `options` of `label` and
    /// `description`) in the board's shape, `multiple` as the harness says. None
    /// for one the JavaScript that read it could not (it threw): a question or
    /// an option that is null, or options that are no list.
    pub fn read(question: &Value, multiple: bool) -> Option<Self> {
        if question.is_null() {
            return None;
        }
        let options = match question.get("options") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(options)) => options
                .iter()
                .map(|option| {
                    (!option.is_null()).then(|| Choice {
                        label: option.get("label").cloned(),
                        description: option.get("description").cloned(),
                    })
                })
                .collect::<Option<Vec<_>>>()?,
            Some(_) => return None,
        };
        Some(Self {
            question: question.get("question").cloned(),
            header: question.get("header").cloned(),
            options,
            multiple,
        })
    }
}

/// An option a question offers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Choice {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<Value>,
}

/// The chief's answer: its message, and the labels picked, one list per question.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Answer {
    #[serde(default)]
    id: Option<i64>,
    #[serde(default)]
    choices: Option<Vec<Vec<String>>>,
}

impl Answer {
    /// The answer's own message, which a door says it received: the API always
    /// gives it, and an answer read from anywhere else may not.
    pub fn id(&self) -> Option<i64> {
        self.id
    }

    /// The labels picked for the question at `at`; none when it has none.
    pub fn picks(&self, at: usize) -> &[String] {
        self.choices
            .as_ref()
            .and_then(|choices| choices.get(at))
            .map_or(&[], Vec::as_slice)
    }
}

/// What came of questions put to the board: the chief's answer; a refusal,
/// with what the window tells its model; or nothing in time, which leaves
/// the questions to the harness's own dialog (no board, a wait that ran out,
/// a board that could not be reached).
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Answered(Answer),
    Refused(String),
    Unanswered,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_a_question_as_the_board_takes_it_options_and_all() {
        let asked = Question::read(
            &json!({
                "question": "Which colour?", "header": "Colour",
                "options": [{ "label": "red", "description": "Warm" }, { "label": "blue" }, "green"],
            }),
            true,
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(asked).unwrap(),
            json!({
                "question": "Which colour?", "header": "Colour",
                "options": [{ "label": "red", "description": "Warm" }, { "label": "blue" }, {}],
                "multiple": true,
            })
        );
        let bare = Question::read(&json!({ "question": "Go on?" }), false).unwrap();
        assert_eq!(
            serde_json::to_value(bare).unwrap(),
            json!({ "question": "Go on?", "options": [], "multiple": false })
        );
    }

    #[test]
    fn a_question_that_is_no_object_reads_with_nothing_in_it() {
        let asked = Question::read(&json!("Which?"), false).unwrap();
        assert_eq!(
            serde_json::to_value(asked).unwrap(),
            json!({ "options": [], "multiple": false })
        );
    }

    #[test]
    fn a_question_the_javascript_could_not_read_is_none() {
        assert_eq!(Question::read(&json!(null), false), None);
        assert_eq!(Question::read(&json!({ "options": "red" }), false), None);
        assert_eq!(Question::read(&json!({ "options": {} }), false), None);
        assert_eq!(Question::read(&json!({ "options": [null] }), false), None);
        // No list at all is no options.
        let none = Question::read(&json!({ "options": null }), false).unwrap();
        assert!(none.options.is_empty());
    }

    #[test]
    fn the_answer_gives_the_labels_picked_for_each_question() {
        let answer: Answer =
            serde_json::from_value(json!({ "id": 7, "choices": [["a", "b"], []] })).unwrap();
        assert_eq!(answer.picks(0), ["a".to_string(), "b".to_string()]);
        assert!(answer.picks(1).is_empty() && answer.picks(2).is_empty());
        let free: Answer = serde_json::from_value(json!({ "id": 8, "choices": null })).unwrap();
        assert!(free.picks(0).is_empty());
    }
}

#[cfg(test)]
mod fact_footer_tests {
    use super::fact_footer;

    #[test]
    fn a_fact_footer_ends_the_turn_and_names_no_task_work() {
        let text = fact_footer("@lead-1", 9, "cf");
        assert!(
            text.contains("cf answer m-9 \"…\", then end this turn."),
            "{text}"
        );
        assert!(
            text.contains(
                "Nothing else you write in this turn is read as your task's work or result"
            ),
            "{text}"
        );
        assert!(!text.contains("go on where you were"), "{text}");
    }
}
