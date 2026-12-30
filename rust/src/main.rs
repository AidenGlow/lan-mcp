#![windows_subsystem = "windows"]
#[cfg(test)]
mod acceptance;
mod activity;
mod app;
mod cli;
mod common;
mod config;
mod desktop;
mod discovery;
mod ipc;
mod jobs;
mod mcp;
mod native;
mod powershell;
mod session;
mod setup;
mod storage;
mod system;
mod tools;
mod wire;
mod workspace;
use std::{env, io::Write, process::ExitCode};
fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => match app::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                native::error(&e);
                ExitCode::FAILURE
            }
        },
        [s, rest @ ..] if s == "--ui" => cli::run(rest),
        [s] if s == "--stdio" => {
            if mcp::stdio().is_ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        [s] if s == "--notices" => {
            if std::io::stdout()
                .lock()
                .write_all(include_bytes!("../THIRD-PARTY-NOTICES.txt"))
                .is_ok()
            {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        [s] if s == "--self-test" => {
            let items = tools::inventory();
            let ok = wire::Invitation::create().is_ok()
                && wire::Ticket::new().is_ok()
                && system::system_dir().is_ok()
                && items
                    .as_array()
                    .is_some_and(|x| x.len() == tools::TOOL_COUNT);
            let res = serde_json::json!({"ok":ok,"server":config::NAME,"version":env!("CARGO_PKG_VERSION"),
                "ssh_client":system::client_ready(),"service":system::service().summary(),
                "powershell_available":powershell::executable().is_ok(),
                "tools":items.as_array().into_iter().flatten().map(|i|&i["name"]).collect::<Vec<_>>()});
            let _ = writeln!(std::io::stdout().lock(), "{res}");
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        _ => ExitCode::from(2),
    }
}
