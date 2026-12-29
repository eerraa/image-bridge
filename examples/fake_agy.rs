//! Stand-in for the Antigravity CLI, used only by the tests. It checks the flags the
//! adapter passes and imitates the documented event stream of print mode, with the image made by a subagent.

use std::path::PathBuf;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // An account folder. Its file `mode` says how the account behaves.
    let mut account = None;
    let mut data = "antigravity-cli".to_string();
    while let Some(option) = args.first().filter(|a| a.contains("_dir=")).cloned() {
        let (name, value) = option.split_once('=').unwrap();
        match name {
            "--gemini_dir" => account = Some(PathBuf::from(value)),
            "--app_data_dir" => data = value.into(),
            _ => panic!("unknown option {name}"),
        }
        args.remove(0);
    }
    let forced = std::env::var_os("AGY_CLI_FORCE_FILE_TOKEN_STORAGE").is_some();
    assert_eq!(forced, account.is_some());
    let home = account
        .clone()
        .unwrap_or_else(|| std::env::home_dir().unwrap().join(".gemini"));
    let mode = std::fs::read_to_string(home.join("mode")).unwrap_or_default();
    if args == ["usage", "--json"] {
        if mode == "signed-out" {
            eprintln!("Error: Please sign in to view account usage.");
            std::process::exit(1);
        }
        if mode == "unclear" {
            println!("{{}}");
            return;
        }
        let weekly: f64 = mode
            .split_whitespace()
            .next_back()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.0);
        println!(
            r#"{{"command":{{"data":{{"groups":[{{"buckets":[{{"id":"gemini-weekly","remaining_fraction":{weekly},"reset_time":"2999-01-01T00:00:00Z"}},{{"id":"gemini-5h","remaining_fraction":1}}]}}]}}}}}}"#
        );
        return;
    }
    if args == ["login", "--status"] {
        if let Ok(who) = std::fs::read_to_string(home.join("who")) {
            println!("Signed in as {who}.");
        }
        return;
    }
    if account.is_some() {
        std::fs::write(home.join("used"), "").unwrap();
    }
    assert_eq!(args.first().map(String::as_str), Some("--print"));
    assert!(
        args.windows(2)
            .any(|w| w == ["--output-format", "stream-json"])
    );
    assert!(args.iter().any(|a| a.starts_with("--print-timeout")));
    assert!(!args.iter().any(|a| a.contains("skip-permissions")));
    assert!(args.iter().any(|a| a == "--no-server"));
    assert!(std::env::var_os("IMAGE_BRIDGE_ADAPTER").is_some());
    assert!(std::env::var_os("OPENAI_API_KEY").is_none(), "leaked key");
    let prompt = &args[1];
    let mut response = "done";
    if prompt.contains("SIGNED-OUT") {
        eprintln!("authentication required");
        std::process::exit(1);
    } else if mode.starts_with("model-limit") {
        println!(
            r#"{{"event":"result","result":{{"status":"ERROR","error":"Model quota reached"}}}}"#
        );
        std::process::exit(1);
    } else if mode.starts_with("image-limit") {
        response = "IMAGE_LIMIT_REACHED";
    } else if prompt.contains("BUSY-QUOTE") {
        response = "It failed: No capacity available for model nano on the server";
    } else if prompt.contains("BUSY") {
        response = "IMAGE_SERVER_NO_CAPACITY";
    } else if prompt.contains("DECLINE") {
        response = "IMAGE_REQUEST_REFUSED";
    } else if !prompt.contains("NOTHING") {
        let brain = home.join(data).join("brain");
        let hidden = brain.join("conv-1/.tempmediaStorage");
        std::fs::create_dir_all(&hidden).unwrap();
        std::fs::write(
            hidden.join("seen.png"),
            include_bytes!("../assets/mock.png"),
        )
        .unwrap();
        if prompt.contains("ONLY-A-COPY") {
            return;
        }
        let folder = brain.join("conv-2");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("result.jpg"),
            b"\xff\xd8\xff\xe0\0\x04ab\xff\xda\0\x02scan\xff\xd9",
        )
        .unwrap();
        let notes = brain.parent().unwrap().join("conversations");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::write(
            notes.join("conv-2.db"),
            b"/conv-2/result.jpg(\x052\x14gemini-nano-banana-3B",
        )
        .unwrap();
    }
    println!(r#"{{"event":"init","conversation_id":"conv-1","init":{{}}}}"#);
    println!(
        r#"{{"event":"step_update","step_update":{{"conversation_id":"conv-1","subagent_info":{{"subagents":[{{"conversation_id":"conv-2"}}]}}}}}}"#
    );
    println!(
        r#"{{"event":"result","result":{{"conversation_id":"conv-1","status":"SUCCESS","response":"{response}"}}}}"#
    );
}
