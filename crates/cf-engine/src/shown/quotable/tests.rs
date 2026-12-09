//! `quotable`: the words of a program are screened whole and cut after; a reason with no words
//! of a program in it is only masked.

use super::*;

/// What a read of Pi that ended says before the words of Pi.
const ENDED: &str = "pi --mode rpc ended before it answered (exit 1)";

/// A reason of Pi's read, with `said` after the mark.
fn pi_said(said: &str) -> String {
    format!("{ENDED}{IT_SAID}{said}")
}

/// What `quotable` keeps of Pi's words when they are withheld: the description, the code and the
/// sentence.
fn withheld() -> String {
    pi_said(WORDS_WITHHELD)
}

#[test]
fn a_key_with_blanks_in_it_withholds_the_words_of_pi_whole() {
    let said = quotable(&pi_said(
        "extension failed: API_KEY: sk-abcd efghijkl mnopqrst",
    ));
    assert_eq!(said, withheld());
    for piece in [
        "sk-abcd",
        "efghijkl",
        "mnopqrst",
        "API_KEY",
        "extension failed",
    ] {
        assert!(!said.contains(piece), "{piece} in {said}");
    }
}

/// The third reading's probe: the first line was withheld and both continuations were kept.
#[test]
fn a_value_that_runs_over_lines_withholds_the_lines_after_it_too() {
    let said = quotable(&pi_said(
        "Error: extension failed\nAPI_KEY: sk-abcd\nefghijkl\nmnopqrst",
    ));
    assert_eq!(said, withheld());
}

/// The third reading's probe: five lines that begin `password: correct`; a cut to the last four
/// before the look took the label and left the password.
#[test]
fn five_lines_that_begin_with_a_password_are_screened_before_the_cut() {
    let said = quotable(&pi_said(
        "password: correct\nhorse\nbattery\nstaple\nprovider unavailable",
    ));
    assert_eq!(said, withheld());
}

#[test]
fn a_label_far_above_the_last_lines_withholds_them_all() {
    let lines: Vec<String> = std::iter::once("token: abc".to_owned())
        .chain((1..=20).map(|n| format!("line {n}")))
        .collect();
    assert_eq!(quotable(&pi_said(&lines.join("\n"))), withheld());
}

#[test]
fn a_pretty_printed_error_object_holding_an_api_key_is_withheld() {
    let object = "{\n  \"error\": {\n    \"message\": \"provider failed\",\n    \"apiKey\": \"sk-abcd efghijkl\",\n    \"retries\": 3\n  }\n}";
    assert_eq!(quotable(&pi_said(object)), withheld());
}

#[test]
fn a_credential_word_with_a_value_after_it_withholds_the_block_in_any_case() {
    for words in [
        "key: abcdefgh ijklmnop",
        "KEY=abc",
        "ssh_key = a b",
        "x-api-key: 1",
        "token: a b c",
        "Token=abc",
        "\"secret\": \"two words\"",
        "SECRET = 'a b'",
        "password: x y",
        "Authorization: Basic YWxhZGRpbjpvcGVuc2VzYW1l",
        "authorization bearer zzzz yyyy",
        "Bearer abc def",
        "bearer: abc",
        "key:\nthe value on the next line",
        "the line before\nPassword=hunter two\nthe line after",
    ] {
        assert_eq!(quotable(&pi_said(words)), withheld(), "{words}");
    }
}

#[test]
fn the_screens_rule_holds_for_words_a_credential_is_in_with_no_word_to_say_so() {
    for words in [
        "request with sk-abcd was refused",
        "ghp_0123456789abcdefghijklmnopqrstuvwxyzAB",
        "deadbeef cafebabe feedface 0badf00d",
        "see https%3A%2F%2Falice%3Aswordfish%40example.test",
        "MIIEvQIBADANBgkq\nhkiG9w0BAQEFAASC",
        // A name the wrap cut in two is whole only at the join of the lines: neither row names a
        // secret alone.
        "cannot read pass\nword from disk",
        "the access tok\nen was refused",
    ] {
        assert_eq!(quotable(&pi_said(words)), withheld(), "{words}");
    }
}

/// What the user is told when Pi's words hold no credential: the description, the code, and the
/// last lines of what it said, one to a line.
#[test]
fn the_words_of_pi_that_hold_no_credential_are_quoted_as_they_were() {
    let said = "Error: Failed to load extension \"/x/e.ts\": Cannot find module 'left-pad'\nHint: Start without extensions using \"pi -ne\".";
    assert_eq!(quotable(&pi_said(said)), pi_said(said));
    for words in [
        "key not found",
        "the key",
        "keyboard: us",
        "Pi lists no model: no provider is set up",
    ] {
        assert_eq!(quotable(&pi_said(words)), pi_said(words), "{words}");
    }
}

#[test]
fn only_the_last_lines_that_passed_are_quoted_and_a_stack_is_never_quoted() {
    let said: String = (1..=9).map(|n| format!("line {n}\n")).collect();
    assert_eq!(
        quotable(&pi_said(&said)),
        pi_said("line 6\nline 7\nline 8\nline 9")
    );
    let with_frames = "Error: boom\n    at one (a.js:1:1)\n    at two (b.js:2:2)\n";
    assert_eq!(quotable(&pi_said(with_frames)), pi_said("Error: boom"));
    // Nothing but frames and blanks: nothing of Pi's words is said, nor the mark.
    assert_eq!(quotable(&pi_said("    at one (a.js:1:1)\n\n  \n")), ENDED);
    let wide = "é".repeat(2_000);
    let cut = quotable(&pi_said(&wide));
    let words = cut.strip_prefix(&format!("{ENDED}{IT_SAID}")).unwrap();
    assert_eq!(words.chars().count(), QUOTE_CHARS + 1);
    assert!(words.ends_with('…'));
}

/// A frame is never quoted, but it is looked at with the rest (T-1276,
/// `frame-label-continuation`): a frame whose path names a credential word withholds the block, as
/// a line of prose that names one does. That is the cost of the rule, and of a frame that is also
/// the label of the lines below it; a frame that names none is set aside from what is quoted.
#[test]
fn a_stack_frame_that_names_a_credential_word_withholds_the_block_though_it_is_never_quoted() {
    let said = "Error: Failed to load extension \"/x/e.ts\": boom\n    at load (/x/node_modules/token-lib/auth/index.js:1:1)";
    assert_eq!(quotable(&pi_said(said)), withheld());
    let said = "Error: Failed to load extension \"/x/e.ts\": boom\n    at load (/x/node_modules/lib/index.js:1:1)";
    assert_eq!(
        quotable(&pi_said(said)),
        pi_said("Error: Failed to load extension \"/x/e.ts\": boom")
    );
}

/// Only a line of the shape of a frame is set aside: prose that begins with `at` is screened,
/// for it may be the label of the value below it.
#[test]
fn a_line_that_begins_with_at_and_is_no_frame_is_screened_with_the_rest() {
    for words in [
        "at the end, token:\nabcd efgh",
        "at least one key:\nsk-abcd",
        "at the top: password\ncorrect horse",
    ] {
        assert_eq!(quotable(&pi_said(words)), withheld(), "{words}");
    }
    // Prose that begins with `at` and names no credential is no frame: it is quoted.
    let prose = "Error: boom\nat startup the extension failed to load";
    assert_eq!(quotable(&pi_said(prose)), pi_said(prose));
    for frame in [
        "at load (/x/e.ts:1:1)",
        "at /x/e.ts:12:34",
        "at async Promise.all (index 0)",
        "at Object.<anonymous> (/x/e.js:3:9)",
        "at new Promise (<anonymous>)",
        "at Array.map (native)",
        "at Module._compile (node:internal/modules/cjs/loader:1554:14)",
    ] {
        let said = quotable(&pi_said(&format!("Error: boom\n{frame}")));
        assert!(
            said == pi_said("Error: boom")
                || said == pi_said("Error: boom\nat async Promise.all (index 0)"),
            "{frame}: {said}"
        );
    }
}

#[test]
fn the_lines_that_are_quoted_are_masked_as_a_note_masks_them() {
    let said = quotable(&pi_said(
        "fetch failed: https://alice:swordfish@example.invalid/x",
    ));
    assert_eq!(
        said,
        pi_said("fetch failed: https://[masked]@example.invalid/x")
    );
}

/// ConsensFlow's own description stays before the mark whatever Pi said, and is masked as a
/// note masks, not screened: it names packages and extensions by name, and a package called
/// `token-provider` is not a credential.
#[test]
fn the_description_before_the_mark_is_kept_and_what_pi_was_loading_is_named() {
    let reason = format!(
        "pi --mode rpc did not answer within 30 s. Pi loads the packages and extensions it has \
         before it lists, and one of them may be waiting for something (packages \
         npm:@scope/token-provider@1.2.3; extensions ./oauth.ts){IT_SAID}password: correct\nhorse"
    );
    let told = quotable(&reason);
    assert!(
        told.starts_with(
            "pi --mode rpc did not answer within 30 s. Pi loads the packages and extensions it has \
             before it lists, and one of them may be waiting for something (packages \
             npm:@scope/token-provider@1.2.3; extensions ./oauth.ts)"
        ),
        "{told}"
    );
    assert!(
        told.ends_with(WORDS_WITHHELD) && !told.contains("horse"),
        "{told}"
    );
}

/// The first mark is where the program's words begin: a mark among them, forged to make what
/// follows pass for ConsensFlow's, only makes the block longer.
#[test]
fn a_mark_forged_among_the_words_of_pi_begins_nothing() {
    let reason = pi_said(&format!("fine\n{IT_SAID}password: correct\nhorse"));
    assert_eq!(quotable(&reason), withheld());
    let reason = pi_said(&format!("password: correct\nhorse{IT_SAID}the rest"));
    assert_eq!(quotable(&reason), withheld());
}

/// A reason with no mark is no program's words. It is masked as it was in round 2, and the
/// login, key and billing messages of the other harnesses read as they did (the third reading,
/// F9). The words of the screens' rule, applied to them, withheld every one.
#[test]
fn a_reason_with_no_mark_is_only_masked_so_the_login_and_billing_messages_read_as_they_did() {
    for words in [
        "Invalid API key · Please run /login",
        "its login was refused: Invalid API key",
        "Not logged in. Run `devin auth login` to authenticate.",
        "devin models list --format json: Not logged in. Run `devin auth login` to authenticate.",
        "No Meta credentials were found. Run `muse login`.",
        "API error 401 [request_id=x]: invalid api key (authentication_error)",
        "credential error: authentication failed for the account",
        "deferred_token_held",
        "key: abc",
        "Invalid key: expected string",
    ] {
        assert_eq!(quotable(words), words, "{words}");
    }
    // What the mask hides, it hides in them too: a key a harness echoes.
    assert_eq!(
        quotable("it said sk-live_0123456789abcdefghijklmnop"),
        "it said [masked]"
    );
    // The mask is the weaker rule, and it is all those harnesses' own messages get: it hides the
    // first word of a password and no more. Pi's words, which a program of the human's writes,
    // are what the block rule is for.
    assert_eq!(
        quotable("password: correct horse battery staple"),
        "password: [masked] horse battery staple"
    );
}

#[test]
fn a_reason_with_nothing_is_nothing() {
    assert_eq!(quotable(""), "");
    assert_eq!(quotable(&pi_said("")), ENDED);
}

/// T-1276, `frame-label-continuation`: a line of the shape of a frame was set aside before the
/// look, and a label in it went with it; the three words of its value on the lines below it
/// were quoted. Every line is looked at, a frame among them; a frame is only never quoted.
#[test]
fn a_label_in_a_line_of_the_shape_of_a_frame_withholds_the_lines_of_its_value() {
    for words in [
        "at password: correct (native)\nhorse\nbattery\nstaple",
        "    at password: correct (native)\n    horse\n    battery\n    staple\n",
        "Error: boom\nat password: correct (native)\nhorse\nbattery\nstaple",
        "at token: abcd (a.js:1:2)\nefgh ijkl mnop",
        "at load (<anonymous>)\nat api_key: red (index 0)\ngreen blue",
    ] {
        let said = quotable(&pi_said(words));
        assert_eq!(said, withheld(), "{words:?}");
        for value in [
            "correct",
            "horse",
            "battery",
            "staple",
            "abcd",
            "green blue",
        ] {
            assert!(!said.contains(value), "{value} in {said}");
        }
    }
}

/// T-1276, `wrapped-url-userinfo`: a line end in the middle of a URL's user and password left
/// neither line with both of them, and the half before the end was quoted.
#[test]
fn a_url_whose_user_and_password_a_line_end_splits_withholds_the_block() {
    for words in [
        "FetchError: https://alder:copper\nwillow@host.invalid/catalog",
        "FetchError: https://alder:\ncopperwillow@host.invalid/catalog",
        "FetchError: https://al\nder:copperwillow@host.invalid/catalog",
        "FetchError: https://alder:cop\nperwil\nlow@host.invalid/catalog",
        "FetchError: https://alder:copper\r\nwillow@host.invalid/catalog",
        "FetchError: https://alder:copper\n   willow@host.invalid/catalog",
        "FetchError: https://\nalder:copperwillow@host.invalid/catalog",
        "FetchError: https://alder:copperwillow\n@host.invalid/catalog",
    ] {
        let said = quotable(&pi_said(words));
        assert_eq!(said, withheld(), "{words:?}");
        for value in ["alder", "copper", "willow"] {
            assert!(!said.contains(value), "{value} in {said}");
        }
    }
    // A URL with no password in it, a line end after it, and a host on the next line, are none.
    for words in [
        "FetchError: request to https://catalog.invalid/models failed\nCheck your network.",
        "see https://host.invalid/a\nthen write to the owner",
    ] {
        assert_eq!(quotable(&pi_said(words)), pi_said(words), "{words:?}");
    }
}

/// What a read of Pi puts after the mark when it kept only the end of what Pi said (the label
/// of a value can be in the front it lost): the sentence, and it is told as it stands.
#[test]
fn the_sentence_a_cut_read_put_in_place_of_pis_words_is_told_as_it_stands() {
    assert_eq!(quotable(&withheld()), withheld());
}

/// T-1276, `frame-wrapped-token`: a frame between the two halves of a name or a token the wrap
/// cut in two. Every line is looked at, and so are the lines that are no frame, joined as they
/// are with the frames out of the way: `s` / `at load (native)` / `k-fake…` is `sk-fake…`.
#[test]
fn a_name_or_token_cut_in_two_with_a_frame_between_its_halves_is_found_at_the_join() {
    for words in [
        "s\nat load (native)\nk-fakeCloverOak12345",
        "passw\n    at load (/x/e.ts:1:1)\nord: invented-otter-river",
        "Error: boom:\ngh\nat async Promise.all (index 0)\np_FAKEAspenMaple1234567890123456",
    ] {
        let said = quotable(&pi_said(words));
        assert_eq!(said, withheld(), "{words:?}");
    }
}

/// T-1276, item d: Pi's harmless hints that only name a credential's word are withheld with the
/// rest (the cost of the rule: `OPENAI_API_KEY is not set`, `OAuth login expired`, an `npm
/// install oauth-helper`, `Unexpected token: }`, `monkey: expected integer`), and no list of
/// them is kept, for each list reopens the case of `token: expired`. What stands in their place
/// says where to read them.
#[test]
fn a_hint_that_only_names_a_credential_is_withheld_with_a_pointer_to_where_to_read_it() {
    for hint in [
        "OPENAI_API_KEY is not set\nrun pi /login",
        "OAuth login expired. Run /login",
        "Run npm install oauth-helper",
        "Unexpected token: }",
        "monkey: expected integer",
        "Invalid key: expected string",
    ] {
        let said = quotable(&pi_said(hint));
        assert_eq!(said, withheld(), "{hint}");
        assert!(
            said.ends_with("run Pi in a terminal to read what it says)"),
            "{said}"
        );
        assert!(!said.contains(hint.lines().next().unwrap()), "{said}");
    }
}

/// The joint review T-1322, blocker 2: a credential's name with a value after it, whatever the
/// value's length, withholds the block, and so does a name the wrap or a delimiter hides. The
/// first inputs are the ones a quoting policy that left short values to the masker printed.
#[test]
fn the_labelled_values_a_policy_of_leaving_short_ones_to_the_masker_quoted_are_withheld() {
    for words in [
        "key: abc",
        "token: a b c",
        "Bearer abc",
        "password\nhunter22",
        "pass\nword\nhunter22",
        "key: redgreenblue",
        "key: abcdefgh ijklmnop",
        "DB_PASS_WORD=redgreenblue",
        "password%3Ahunter22",
        "--password hunter22",
        "Authentication failed\nhunter22",
        "OPENAI_API_KEY is not set\nhunter22",
        "Invalid key: expected string\nkey: abc",
        "OAuth login expired\npassword\nhunter22",
        "at the top\nkey:\nabc",
        "Unexpected token: }\ntok\nen: abc",
    ] {
        assert_eq!(quotable(&pi_said(words)), withheld(), "{words:?}");
    }
}

const SETUPS: &str = include_str!("../../../../cf-harness/tests/fixtures/pi-homes/scenarios.json");
const RECORDED: &str =
    include_str!("../../../../cf-harness/tests/fixtures/pi-homes/answers-mac.json");

/// The words the recorded Pi 1.5.0 gave for the setup that ended on a failed extension.
fn recorded_failure() -> String {
    let all: serde_json::Value = serde_json::from_str(RECORDED).unwrap();
    all["scenarios"]["extension-fails"]["with"]["stderr"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The ten setups the live suite reads (`tests/fixtures/pi-homes`), each read with the extensions
/// Pi loads and without: the words of a Pi that fails in each, 82 strings with the recorded one.
/// A policy that quoted Pi's hints because they hold no credential quoted all of them, and
/// every one beside a credential on the next line (`key: abc`, `password: hunter22`). Under the
/// chosen policy each is quoted as it was or withheld, and none is quoted beside a credential:
/// the hint and the secret-bearing block need different provenance, not a pass-list.
#[test]
fn the_failures_of_the_recorded_setups_are_never_quoted_beside_a_credential() {
    let recorded = recorded_failure();
    let setups: serde_json::Value = serde_json::from_str(SETUPS).unwrap();
    let answers: serde_json::Value = serde_json::from_str(RECORDED).unwrap();
    let setups = setups["scenarios"].as_array().unwrap();
    assert_eq!(setups.len(), 10, "the ten recorded setups");
    let mut strings = vec![recorded.trim().to_owned()];
    for setup in setups {
        let name = setup["name"].as_str().unwrap();
        for read in ["with", "without"] {
            let answer = &answers["scenarios"][name][read];
            assert!(!answer.is_null(), "{name} {read}");
            strings.extend(setup["files"].as_object().unwrap().keys().map(|file| {
                recorded
                    .replace("extensions/broken.ts", file)
                    .trim()
                    .to_owned()
            }));
            if let Some(providers) = answer["providers"].as_object() {
                strings.extend(providers.keys().map(|provider| {
                    format!(
                        "Authentication failed for \"{provider}\". Run '/login {provider}' to re-authenticate."
                    )
                }));
            }
            strings.push(format!(
                "Error: Failed to load extension \"<agent>/{name}\": boom"
            ));
        }
    }
    assert!(strings.len() >= 50, "{} strings", strings.len());
    let (mut quoted, mut left_out) = (0, 0);
    for said in &strings {
        let told = quotable(&pi_said(said));
        if told == withheld() {
            left_out += 1;
        } else {
            assert_eq!(told, pi_said(said), "{said}");
            quoted += 1;
        }
        for credential in [
            "password: hunter22",
            "key: abc",
            "token: a b c",
            "Bearer abc",
        ] {
            let beside = format!("{said}\n{credential}");
            assert_eq!(quotable(&pi_said(&beside)), withheld(), "{beside:?}");
        }
    }
    assert!(
        quoted > 0 && left_out > 0,
        "{quoted} quoted, {left_out} withheld"
    );
}

/// A busy model's reason takes the screen a program's words take before a note or the activity
/// text tells it (the issue `a-busy-note-can-carry-a-short-token-or-a-split-url-password`): a
/// short labelled token in Pi's 503, and a URL's password in the second of Claude Code's text
/// blocks, which its reader joins with a newline, are told by neither.
#[test]
fn a_busy_reason_that_may_hold_a_credential_is_withheld() {
    for (case, because, secret) in [
        (
            "Pi's 503, a short labelled token",
            "503 upstream connect error; issuer_token: Zq7vN2mLk4Rt",
            "Zq7vN2mLk4Rt",
        ),
        (
            "a token too short for the masker",
            "503 Service Unavailable token=ab12cd",
            "ab12cd",
        ),
        (
            "a password six characters long",
            "overloaded: password: hunter",
            "hunter",
        ),
        (
            "Claude Code's URL split across its two text blocks",
            "503 overloaded https://user:\nZq7vN2mLk4RtX9@host.invalid/path",
            "Zq7vN2mLk4RtX9",
        ),
        (
            "a URL's user and password split after its user",
            "API Error: 529 https://deploy\n:Zq7vN2mLk4RtX9@gateway.invalid",
            "Zq7vN2mLk4RtX9",
        ),
    ] {
        let told = busy_reason(because);
        assert!(!told.contains(secret), "{case}: {told}");
        assert_eq!(told, BUSY_WORDS_WITHHELD, "{case}");
    }
}

/// A busy model's reason that holds no credential is told as the harness gave it, byte for byte.
#[test]
fn a_busy_reason_with_no_credential_is_told_as_it_was() {
    for because in [
        "Selected model is at capacity. Please try a different model.",
        "503 overloaded",
        "API Error: 500 {\"type\":\"error\",\"error\":{\"type\":\"api_error\",\"message\":\"Internal server error\"}}",
        "529 {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}",
        "503 Service Unavailable: no healthy upstream",
        "Repeated 529 Overloaded errors\nRetrying in 4 seconds",
    ] {
        assert_eq!(busy_reason(because), because);
    }
}

/// A busy reason that holds only what the masker takes, and no credential by the screen, is told
/// masked, not withheld (T-2692's probe): Anthropic's routine 529 and 500 bodies carry a request
/// id of 28 characters, which the masker takes for a token.
#[test]
fn a_busy_reason_with_a_request_id_is_told_masked() {
    let overloaded = "API Error: 529 {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"},\"request_id\":\"req_011CVwz8kHq3XyTnR5bLp2Ds\"}";
    let told = busy_reason(overloaded);
    assert_ne!(told, BUSY_WORDS_WITHHELD, "{told}");
    assert!(
        told.contains("overloaded_error") && told.contains("Overloaded"),
        "{told}"
    );
    assert!(!told.contains("req_011CVwz8kHq3XyTnR5bLp2Ds"), "{told}");
    assert!(told.contains(super::super::mask::MASK), "{told}");
    assert_eq!(told, mask(overloaded).text);
}

/// A 529 that names a dated model id is told masked, with no run of a token's characters told.
#[test]
fn a_busy_reason_naming_a_dated_model_is_told_masked() {
    let dated = "529 Overloaded: claude-sonnet-4-5-20250929 is at capacity";
    let told = busy_reason(dated);
    assert_ne!(told, BUSY_WORDS_WITHHELD, "{told}");
    assert_eq!(told, mask(dated).text);
    assert!(
        told.contains("Overloaded") && told.contains("is at capacity"),
        "{told}"
    );
    // No run of 24 characters of a token's is told as it was.
    let runs = told.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'));
    assert!(runs.into_iter().all(|run| run.len() < 24), "{told}");
}
