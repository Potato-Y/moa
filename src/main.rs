#![windows_subsystem = "windows"]

use moa::app::{self, Args};
use std::{env, panic, process::ExitCode};

fn main() -> ExitCode {
    let korean = app::korean();
    panic::set_hook(Box::new(move |info| {
        app::last_words(true, korean, &info.to_string())
    }));
    let args = env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned());
    let result = Args::parse(args, korean)
        .and_then(|args| app::run(args).map_err(|error| error.to_string()));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            app::last_words(false, korean, &reason);
            ExitCode::FAILURE
        }
    }
}
