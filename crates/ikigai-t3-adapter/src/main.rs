//! The command line. Everything a person reads goes to standard error; `key new` writes the key,
//! and only the key, to standard output, so it can be piped to a clipboard.
#![forbid(unsafe_code)]

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use ikigai_t3_adapter::door::Door;
use ikigai_t3_adapter::gonk::{NotConnected, NOT_CONNECTED};
use ikigai_t3_adapter::key::{day, KeyFile};
use ikigai_t3_adapter::text::log;
use ikigai_t3_adapter::{config, schema, SUPPORTED_T3};
use jiff::Timestamp;

const USAGE: &str = "\
Shows gonk ledgers in T3 Code's Issues panel, read-only.

Usage:
  ikigai-t3-adapter serve      Answer T3 on 127.0.0.1 until stopped.
  ikigai-t3-adapter key new    Make a new key for T3 and print it once. Any earlier key stops working.
  ikigai-t3-adapter --help     Print this text.
  ikigai-t3-adapter --version  Print the version.

Option:
  --config-home DIR            Use DIR instead of the ikigai config home.
";

enum Command {
    Serve,
    KeyNew,
    Help,
    Version,
}

fn main() -> ExitCode {
    let (command, home) = match arguments(std::env::args_os().skip(1)) {
        Ok(parsed) => parsed,
        Err(why) => {
            log(&why);
            eprint!("\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let done = match command {
        Command::Serve => serve(home),
        Command::KeyNew => key_new(home),
        Command::Help => print(USAGE),
        Command::Version => print(&format!(
            "ikigai-t3-adapter {}, for T3 Code {SUPPORTED_T3}\n",
            env!("CARGO_PKG_VERSION")
        )),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            log(&why);
            ExitCode::FAILURE
        }
    }
}

fn arguments(
    mut args: impl Iterator<Item = std::ffi::OsString>,
) -> Result<(Command, Option<PathBuf>), String> {
    let mut words = Vec::new();
    let mut home = None;
    while let Some(arg) = args.next() {
        if arg == "--config-home" {
            let dir = args.next().ok_or("--config-home needs a directory.")?;
            home = Some(PathBuf::from(dir));
        } else {
            words.push(arg.to_string_lossy().into_owned());
        }
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let command = match words.as_slice() {
        ["serve"] => Command::Serve,
        ["key", "new"] => Command::KeyNew,
        ["--help" | "-h" | "help"] => Command::Help,
        ["--version" | "-V"] => Command::Version,
        [] => return Err("Say what to do.".to_string()),
        other => return Err(format!("`{}` is not a command.", other.join(" "))),
    };
    Ok((command, home))
}

fn serve(home: Option<PathBuf>) -> Result<(), String> {
    let home = config::home(home)?;
    let settings = config::load(&home)?;
    let keys = KeyFile::in_home(&home);
    let expires = keys.expires()?;
    let runtime = tokio::runtime::Runtime::new()
        .map_err(|e| format!("The program could not start its threads: {e}."))?;
    runtime.block_on(async {
        let door = Door::open(settings.port).await?;
        log(&format!(
            "ikigai-t3-adapter {}, for T3 Code {SUPPORTED_T3}.",
            env!("CARGO_PKG_VERSION")
        ));
        log(&format!("Listening at {}", door.url()));
        log(&format!(
            "Start T3's server with T3CODE_LINEAR_API_URL={}",
            door.url()
        ));
        log(&if Timestamp::now() < expires {
            format!("The key expires on {}.", day(expires))
        } else {
            format!(
                "The key expired on {}. Run `ikigai-t3-adapter key new`.",
                day(expires)
            )
        });
        log(NOT_CONNECTED);
        let schema = schema::schema(Arc::new(NotConnected), settings.viewer);
        door.serve(schema, keys).await;
        Ok(())
    })
}

fn key_new(home: Option<PathBuf>) -> Result<(), String> {
    let keys = KeyFile::in_home(&config::home(home)?);
    let new = keys.replace(Timestamp::now())?;
    print(&format!("{}\n", new.key))?;
    log("This is the only time the key is shown. Paste it into T3's Linear key field.");
    log(&format!(
        "It works until {}. Any earlier key has stopped working.",
        day(new.expires)
    ));
    log(&format!(
        "Only its SHA-256 is kept, in {}",
        keys.path().display()
    ));
    Ok(())
}

fn print(text: &str) -> Result<(), String> {
    let mut out = std::io::stdout().lock();
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|e| format!("The output could not be written: {e}."))
}
