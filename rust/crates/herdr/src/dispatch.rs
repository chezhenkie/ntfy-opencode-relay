use serde_json::{json, Value};

use crate::error::{clip_error_text, HerdrError};
use crate::runner::Runner;

/// Runs one method against the installed programs.
///
/// `status`, `ls`, and the `hc.*` methods are enumerated adapters. Any
/// other method must be a dotted window command name (segments of a
/// letter followed by letters, digits, `_` or `-`); it runs as
/// `herdr-app do <method>` with the args object as one JSON argument,
/// so newly exposed window commands join the surface without a code
/// change. Malformed or unknown shapes are refused before any program
/// starts.
pub fn execute<R: Runner>(runner: &R, method: &str, args: &Value) -> Result<Value, HerdrError> {
    validate_method(method)?;
    let map = match args {
        Value::Object(map) => map,
        _ => return Err(HerdrError::InvalidArgs),
    };

    let (program, argv, force_text) = match method {
        "status" => {
            if !map.is_empty() {
                return Err(HerdrError::InvalidArgs);
            }
            ("herdr-app", vec!["status".to_string()], false)
        }
        "ls" => {
            if !map.is_empty() {
                return Err(HerdrError::InvalidArgs);
            }
            ("herdr-app", vec!["ls".to_string()], false)
        }
        "hc.ls" => {
            if map.keys().any(|key| key != "all") {
                return Err(HerdrError::InvalidArgs);
            }
            let mut argv = vec!["ls".to_string()];
            if let Some(all) = map.get("all") {
                match all {
                    Value::Bool(true) => argv.push("--all".to_string()),
                    Value::Bool(false) => {}
                    _ => return Err(HerdrError::InvalidArgs),
                }
            }
            ("hc", argv, false)
        }
        "hc.get" => {
            if map.len() != 1 {
                return Err(HerdrError::InvalidArgs);
            }
            let target = target_arg(map)?;
            ("hc", vec!["get".to_string(), target], false)
        }
        "hc.read" => {
            if map.keys().any(|key| key != "target" && key != "lines") {
                return Err(HerdrError::InvalidArgs);
            }
            let target = target_arg(map)?;
            let mut argv = vec!["read".to_string()];
            if let Some(lines) = map.get("lines") {
                let count = match lines {
                    Value::Number(number) => match number.as_u64() {
                        Some(count) => count,
                        None => return Err(HerdrError::InvalidArgs),
                    },
                    _ => return Err(HerdrError::InvalidArgs),
                };
                argv.push("--lines".to_string());
                argv.push(count.to_string());
            }
            argv.push(target);
            // hc.read output is terminal text; JSON-looking output must stay text.
            ("hc", argv, true)
        }
        _ if method.starts_with("hc.") => return Err(HerdrError::UnknownMethod),
        _ => {
            if !is_valid_window_command(method) {
                return Err(HerdrError::UnknownMethod);
            }
            (
                "herdr-app",
                vec![
                    "do".to_string(),
                    method.to_string(),
                    serde_json::to_string(args).unwrap_or_else(|_| "{}".to_string()),
                ],
                false,
            )
        }
    };

    let output = runner.run(program, &argv)?;
    if !output.success {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let text = if !stderr.trim().is_empty() {
            stderr.trim().to_string()
        } else {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if stdout.trim().is_empty() {
                "executor failed".to_string()
            } else {
                stdout.trim().to_string()
            }
        };
        return Err(HerdrError::ExecutionFailed(clip_error_text(&text)));
    }

    let text_value = || json!({"text": String::from_utf8_lossy(&output.stdout).into_owned()});
    if force_text {
        return Ok(text_value());
    }
    match serde_json::from_slice::<Value>(&output.stdout) {
        Ok(value) => Ok(value),
        Err(_) => Ok(text_value()),
    }
}

fn validate_method(method: &str) -> Result<(), HerdrError> {
    if method.is_empty() || method.chars().count() > 64 || method.chars().any(|ch| ch.is_control())
    {
        Err(HerdrError::InvalidMethod)
    } else {
        Ok(())
    }
}

fn target_arg(map: &serde_json::Map<String, Value>) -> Result<String, HerdrError> {
    match map.get("target") {
        Some(Value::String(target)) if !target.is_empty() => Ok(target.clone()),
        _ => Err(HerdrError::InvalidArgs),
    }
}

fn is_valid_window_command(method: &str) -> bool {
    let mut segments = method.split('.');
    let first = match segments.next() {
        Some(segment) => segment,
        None => return false,
    };
    if !valid_segment(first) {
        return false;
    }
    let mut count = 1;
    for segment in segments {
        count += 1;
        if !valid_segment(segment) {
            return false;
        }
    }
    count >= 2
}

fn valid_segment(segment: &str) -> bool {
    let mut chars = segment.chars();
    match chars.next() {
        Some(first) => {
            first.is_ascii_alphabetic()
                && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::{FakeRunner, ProgramOutput};

    fn ok_runner(stdout: &str) -> FakeRunner {
        FakeRunner::new(vec![Ok(ProgramOutput::ok(stdout.to_string()))])
    }

    fn unused_runner() -> FakeRunner {
        ok_runner("")
    }

    fn assert_no_calls(runner: &FakeRunner) {
        assert_eq!(runner.call_count(), 0);
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn status_runs_herdr_app_status_and_parses_json() {
        let runner = ok_runner(r#"{"ready":true}"#);
        let result = execute(&runner, "status", &json!({})).unwrap();
        assert_eq!(result, json!({"ready": true}));
        assert_eq!(
            runner.calls(),
            vec![("herdr-app".to_string(), vec!["status".to_string()])]
        );
    }

    #[test]
    fn ls_non_json_stdout_becomes_text() {
        let runner = ok_runner("pane one\npane two");
        let result = execute(&runner, "ls", &json!({})).unwrap();
        assert_eq!(result, json!({"text": "pane one\npane two"}));
        assert_eq!(
            runner.calls(),
            vec![("herdr-app".to_string(), vec!["ls".to_string()])]
        );
    }

    #[test]
    fn status_with_non_empty_args_is_invalid_args_and_makes_no_calls() {
        let runner = unused_runner();
        let result = execute(&runner, "status", &json!({"verbose": true}));
        assert!(matches!(result, Err(HerdrError::InvalidArgs)));
        assert_no_calls(&runner);
    }

    #[test]
    fn ls_with_non_empty_args_is_invalid_args_and_makes_no_calls() {
        let runner = unused_runner();
        let result = execute(&runner, "ls", &json!({"all": true}));
        assert!(matches!(result, Err(HerdrError::InvalidArgs)));
        assert_no_calls(&runner);
    }

    #[test]
    fn hc_ls_flags() {
        let runner = ok_runner(r#"[]"#);
        execute(&runner, "hc.ls", &json!({})).unwrap();
        assert_eq!(runner.calls()[0].0, "hc");
        assert_eq!(runner.calls()[0].1, vec!["ls".to_string()]);

        let runner = ok_runner(r#"[]"#);
        execute(&runner, "hc.ls", &json!({"all": true})).unwrap();
        assert_eq!(
            runner.calls()[0].1,
            vec!["ls".to_string(), "--all".to_string()]
        );

        let runner = ok_runner(r#"[]"#);
        execute(&runner, "hc.ls", &json!({"all": false})).unwrap();
        assert_eq!(runner.calls()[0].1, vec!["ls".to_string()]);
    }

    #[test]
    fn hc_ls_rejects_non_bool_all_and_unknown_keys() {
        let runner = unused_runner();
        let result = execute(&runner, "hc.ls", &json!({"all": "yes"}));
        assert!(matches!(result, Err(HerdrError::InvalidArgs)));
        assert_no_calls(&runner);

        let runner = unused_runner();
        let result = execute(&runner, "hc.ls", &json!({"bogus": true}));
        assert!(matches!(result, Err(HerdrError::InvalidArgs)));
        assert_no_calls(&runner);
    }

    #[test]
    fn hc_get_validates_target() {
        for args in [
            json!({}),
            json!({"target": ""}),
            json!({"target": 42}),
            json!({"target": "review", "extra": true}),
        ] {
            let runner = unused_runner();
            let result = execute(&runner, "hc.get", &args);
            assert!(matches!(result, Err(HerdrError::InvalidArgs)));
            assert_no_calls(&runner);
        }
    }

    #[test]
    fn hc_get_happy_path() {
        let runner = ok_runner(r#"{"name":"review"}"#);
        let result = execute(&runner, "hc.get", &json!({"target": "review"})).unwrap();
        assert_eq!(result, json!({"name": "review"}));
        assert_eq!(runner.calls()[0].0, "hc");
        assert_eq!(
            runner.calls()[0].1,
            vec!["get".to_string(), "review".to_string()]
        );
    }

    #[test]
    fn hc_read_argv_and_forced_text() {
        let runner = ok_runner("hello");
        execute(&runner, "hc.read", &json!({"target": "review"})).unwrap();
        assert_eq!(runner.calls()[0].0, "hc");
        assert_eq!(
            runner.calls()[0].1,
            vec!["read".to_string(), "review".to_string()]
        );

        let runner = ok_runner("hello");
        execute(
            &runner,
            "hc.read",
            &json!({"target": "review", "lines": 100}),
        )
        .unwrap();
        assert_eq!(
            runner.calls()[0].1,
            vec![
                "read".to_string(),
                "--lines".to_string(),
                "100".to_string(),
                "review".to_string()
            ]
        );

        let runner = ok_runner(r#"{"lines":[]}"#);
        let result = execute(&runner, "hc.read", &json!({"target": "review"})).unwrap();
        assert_eq!(result, json!({"text": r#"{"lines":[]}"#}));
    }

    #[test]
    fn hc_read_rejects_bad_lines() {
        for lines in [json!(1.5), json!("100"), json!(-5)] {
            let runner = unused_runner();
            let result = execute(
                &runner,
                "hc.read",
                &json!({"target": "review", "lines": lines}),
            );
            assert!(matches!(result, Err(HerdrError::InvalidArgs)));
            assert_no_calls(&runner);
        }
    }

    #[test]
    fn hc_read_rejects_missing_target_and_unknown_keys() {
        for args in [
            json!({}),
            json!({"lines": 10}),
            json!({"target": "review", "bogus": true}),
        ] {
            let runner = unused_runner();
            let result = execute(&runner, "hc.read", &args);
            assert!(matches!(result, Err(HerdrError::InvalidArgs)), "{args}");
            assert_no_calls(&runner);
        }
    }

    #[test]
    fn window_command_passes_args_as_one_json_string() {
        let runner = ok_runner(r#"{"done":true}"#);
        let args = json!({"direction": "vertical", "ratio": 0.5});
        let result = execute(&runner, "pane.split", &args).unwrap();
        assert_eq!(result, json!({"done": true}));
        let calls = runner.calls();
        assert_eq!(calls[0].0, "herdr-app");
        assert_eq!(calls[0].1.len(), 3);
        assert_eq!(calls[0].1[0], "do");
        assert_eq!(calls[0].1[1], "pane.split");
        let passed: Value = serde_json::from_str(&calls[0].1[2]).unwrap();
        assert_eq!(passed, args);
    }

    #[test]
    fn unknown_hc_method_is_unknown_method() {
        let runner = unused_runner();
        let result = execute(&runner, "hc.bogus", &json!({}));
        assert!(matches!(result, Err(HerdrError::UnknownMethod)));
        assert_no_calls(&runner);
    }

    #[test]
    fn invalid_window_command_shapes_are_unknown_method() {
        for method in ["banana", "pane..split", "-pane.split", "pane."] {
            let runner = unused_runner();
            let result = execute(&runner, method, &json!({}));
            assert!(
                matches!(result, Err(HerdrError::UnknownMethod)),
                "method {method:?}"
            );
            assert_no_calls(&runner);
        }
    }

    #[test]
    fn invalid_methods_are_invalid_method() {
        let long = "a".repeat(65);
        for method in ["", long.as_str(), "pane.\nsplit"] {
            let runner = unused_runner();
            let result = execute(&runner, method, &json!({}));
            assert!(
                matches!(result, Err(HerdrError::InvalidMethod)),
                "method {method:?}"
            );
            assert_no_calls(&runner);
        }
    }

    #[test]
    fn non_object_args_are_invalid_args() {
        for args in [json!([]), json!("text")] {
            let runner = unused_runner();
            let result = execute(&runner, "status", &args);
            assert!(matches!(result, Err(HerdrError::InvalidArgs)));
            assert_no_calls(&runner);
        }
    }

    #[test]
    fn failed_exit_clips_error_text_to_512_chars() {
        let runner = FakeRunner::new(vec![Ok(ProgramOutput::failed("", "e".repeat(600)))]);
        let result = execute(&runner, "status", &json!({}));
        match result {
            Err(HerdrError::ExecutionFailed(message)) => {
                assert_eq!(message.chars().count(), 512)
            }
            other => panic!("expected ExecutionFailed, got {other:?}"),
        }
    }

    #[test]
    fn runner_error_propagates_unchanged() {
        let runner = FakeRunner::new(vec![Err(HerdrError::SpawnFailed("no hc".to_string()))]);
        let result = execute(&runner, "hc.ls", &json!({}));
        assert!(matches!(result, Err(HerdrError::SpawnFailed(_))));
    }
}
