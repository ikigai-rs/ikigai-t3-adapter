//! The command line. Everything a person reads goes to standard error; `key new` writes the key,
//! and only the key, to standard output, so it can be piped to a clipboard.
#![forbid(unsafe_code)]

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use ikigai_t3_adapter::codes::{read_code, CodeFile, Plan, Set};
use ikigai_t3_adapter::config::Settings;
use ikigai_t3_adapter::door::Door;
use ikigai_t3_adapter::gonk::Inventory;
use ikigai_t3_adapter::key::{day, KeyFile};
use ikigai_t3_adapter::ledgers::Ledgers;
use ikigai_t3_adapter::quic::{Certificate, CertificateFiles, QuicGonk};
use ikigai_t3_adapter::text::log;
use ikigai_t3_adapter::{config, schema, SUPPORTED_T3};
use jiff::Timestamp;

const USAGE: &str = "\
Shows gonk ledgers in T3 Code's Issues panel, with comments and guarded state changes.

Usage:
  ikigai-t3-adapter serve      Answer T3 on 127.0.0.1 until stopped.
  ikigai-t3-adapter check      Say which gonk, certificate, ledgers and codes serve would use.
                               It writes nothing.
  ikigai-t3-adapter key new    Make a new key for T3 and print it once. Any earlier key stops working.
  ikigai-t3-adapter code set <ledger> <CODE>
                               Give a ledger the code T3 shows for it, such as APP in APP-12. A
                               ledger keeps its code for good.
  ikigai-t3-adapter --help     Print this text.
  ikigai-t3-adapter --version  Print the version.

Option:
  --config-home DIR            Use DIR instead of the ikigai config home.
";

enum Command {
    Serve,
    Check,
    KeyNew,
    CodeSet { ledger: String, code: String },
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
        Command::Check => check(home),
        Command::KeyNew => key_new(home),
        Command::CodeSet { ledger, code } => code_set(home, &ledger, &code),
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
        ["check"] => Command::Check,
        ["key", "new"] => Command::KeyNew,
        ["code", "set", ledger, code] => Command::CodeSet {
            ledger: ledger.to_string(),
            code: code.to_string(),
        },
        ["code", "set", ..] => {
            return Err(
                "`code set` needs a ledger and a code, as in `code set my-app APP`.".to_string(),
            )
        }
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
    let (gonk, certificate) = gonk(&settings)?;
    let codes = CodeFile::in_home(&home);
    let ledgers = Ledgers::new(gonk, codes.clone());
    let runtime = tokio::runtime::Runtime::new()
        .map_err(|e| format!("The program could not start its threads: {e}."))?;
    let door = runtime.block_on(Door::open(settings.port))?;
    introduce(&settings, &certificate, &codes);
    // Not inside `block_on`, because it blocks.
    match ledgers.start()? {
        Ok(plan) => describe(&plan),
        Err(why) => log(&format!("{} T3's next query tries again.", why.in_full())),
    }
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
    let site = schema::Site {
        viewer: settings.viewer,
        page: settings.gonk_page,
        principal: certificate.principal(),
    };
    let schema = schema::schema(Arc::new(ledgers), site);
    runtime.block_on(door.serve(schema, keys));
    Ok(())
}

fn check(home: Option<PathBuf>) -> Result<(), String> {
    let home = config::home(home)?;
    let settings = config::load(&home)?;
    let (gonk, certificate) = gonk(&settings)?;
    let codes = CodeFile::in_home(&home);
    introduce(&settings, &certificate, &codes);
    let plan = Ledgers::new(gonk, codes).look()?;
    describe(&plan);
    if !plan.shown.is_empty() {
        // gonk has no read that says what a grant allows, and a comment cannot be taken back.
        log(COMMENTS_UNKNOWN);
    }
    Ok(())
}

/// What `check` says of comments, because it cannot tell.
const COMMENTS_UNKNOWN: &str = "Whether gonk lets T3 comment in each of these ledgers cannot be \
     told without writing a comment, which `check` never does. On gonk's machine, `ikigai-gonk \
     client list` shows this certificate's grant.";

/// gonk as the settings name it, and the certificate, which must be there from the start.
fn gonk(settings: &Settings) -> Result<(QuicGonk, Certificate), String> {
    let files = files(settings);
    let certificate = files.load()?;
    let gonk = QuicGonk::new(settings.gonk, files).with_lease(format!("{}s", settings.claim_lease));
    Ok((gonk, certificate))
}

fn files(settings: &Settings) -> CertificateFiles {
    CertificateFiles {
        dir: settings.cert_dir.clone(),
        server: settings.server_cert.clone(),
    }
}

/// Says what this is, which gonk it reads and who it is there, and whether there are no codes yet.
fn introduce(settings: &Settings, certificate: &Certificate, codes: &CodeFile) {
    log(&format!(
        "ikigai-t3-adapter {}, for T3 Code {SUPPORTED_T3}.",
        env!("CARGO_PKG_VERSION")
    ));
    log(&format!("gonk is at {}.", settings.gonk));
    log(&format!(
        "The certificate is {}, with the fingerprint {}.",
        files(settings).client().display(),
        certificate.fingerprint
    ));
    if codes.is_missing() {
        // This program cannot tell a first start from a lost file. The person can.
        log(&format!(
            "There is no codes file {}, so every ledger gets a new code. If T3 has shown your \
             ledgers before, stop this program and bring the file back first.",
            codes.path().display()
        ));
    }
}

/// Says which ledgers T3 is shown and which it is not.
fn describe(plan: &Plan) {
    for (ledger, code) in &plan.shown {
        log(&format!("T3 shows the ledger `{ledger}` as {code}."));
    }
    if plan.shown.is_empty() && plan.left_out.is_empty() {
        log(
            "T3 shows no ledger yet. gonk lists a ledger once something is filed in it and this \
             certificate may read it.",
        );
    }
    for left_out in &plan.left_out {
        log(&left_out.to_string());
    }
}

/// gonk is asked first, because a code is for good: one given to a name with a typing mistake in
/// it could never be used again.
fn code_set(home: Option<PathBuf>, ledger: &str, code: &str) -> Result<(), String> {
    let home = config::home(home)?;
    let settings = config::load(&home)?;
    let code = read_code(code)?;
    let codes = CodeFile::in_home(&home);
    codes.load()?;
    let listed = gonk(&settings)?.0.names().map_err(|why| {
        format!(
            "{} No code was set, because one is given only to a ledger gonk lists.",
            why.in_full()
        )
    })?;
    if !listed.iter().any(|name| name == ledger) {
        return Err(format!(
            "gonk lists no ledger named `{ledger}` for this certificate, so no code was set."
        ));
    }
    log(&match codes.set(ledger, &code)? {
        Set::Given => format!("T3 shows the ledger `{ledger}` as {code} from its next query on."),
        Set::Already => format!("The ledger `{ledger}` has the code {code} already."),
    });
    Ok(())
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
