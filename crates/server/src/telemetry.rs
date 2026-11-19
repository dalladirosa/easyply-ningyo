//! Tracing init. Logs go to stderr: stdout is reserved for command output
//! (e.g. `create-user` prints the token for scripts to capture).

use tracing_subscriber::EnvFilter;

/// Call once at startup. `LOG_FORMAT=json` emits structured logs; otherwise pretty.
pub fn init() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,career_server=debug"));
    let format = std::env::var("LOG_FORMAT").unwrap_or_else(|_| "pretty".into());
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_writer(std::io::stderr);
    if format == "json" {
        builder.json().init();
    } else {
        builder.pretty().init();
    }
}
