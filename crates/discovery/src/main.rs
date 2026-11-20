use clap::{Parser, Subcommand};
use ningyo_core::{open_or_reset, Rules, Salary, Source, Watch, WorkMode};
use ningyo_discovery::{feed_url, run_pass, HttpFetch};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "ningyo-discover")]
struct Cli {
    #[arg(long, env = "NINGYO_DB", global = true)]
    db: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Rules {
        #[command(subcommand)]
        command: RulesCommand,
    },
    Watch {
        #[command(subcommand)]
        command: WatchCommand,
    },
    Run,
}

#[derive(Subcommand)]
enum RulesCommand {
    Show,
    /// Replace all rules; omitted lists and criteria are cleared.
    Set {
        #[arg(long)]
        role: Vec<String>,
        #[arg(long)]
        location: Vec<String>,
        #[arg(long, default_value = "any")]
        mode: WorkMode,
        #[arg(long, requires = "currency", value_parser = positive_amount)]
        min_salary: Option<f64>,
        #[arg(long, requires = "min_salary")]
        currency: Option<String>,
        #[arg(long, requires = "abroad_currency", value_parser = positive_amount)]
        min_salary_abroad: Option<f64>,
        #[arg(long, requires = "min_salary_abroad")]
        abroad_currency: Option<String>,
        #[arg(long)]
        prefer_remote: bool,
        #[arg(long)]
        prefer_relocation: bool,
        #[arg(long)]
        skip: Vec<String>,
    },
}

fn positive_amount(s: &str) -> Result<f64, String> {
    let amount: f64 = s.parse().map_err(|_| "invalid salary")?;
    if amount.is_finite() && amount >= 0.0 {
        Ok(amount)
    } else {
        Err("salary must be finite and nonnegative".into())
    }
}

#[derive(Subcommand)]
enum WatchCommand {
    Add {
        source: Source,
        token: String,
        #[arg(long)]
        name: Option<String>,
    },
    Remove {
        source: Source,
        token: String,
    },
    List,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let db = cli.db.ok_or("--db or NINGYO_DB is required")?;
    if db.as_os_str().is_empty() {
        return Err("--db or NINGYO_DB must not be empty".into());
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64;
    let store = open_or_reset(&db, now, false)?;
    match cli.command {
        Command::Rules { command } => match command {
            RulesCommand::Show => println!("{:#?}", store.rules()?),
            RulesCommand::Set {
                role,
                location,
                mode,
                min_salary,
                currency,
                min_salary_abroad,
                abroad_currency,
                prefer_remote,
                prefer_relocation,
                skip,
            } => {
                let rules = Rules {
                    roles: role,
                    locations: location,
                    mode,
                    min_salary: min_salary.map(|amount| Salary {
                        amount,
                        currency: currency.unwrap_or_default(),
                    }),
                    skipped_companies: skip,
                    min_salary_abroad: min_salary_abroad.map(|amount| Salary {
                        amount,
                        currency: abroad_currency.unwrap_or_default(),
                    }),
                    prefer_remote,
                    prefer_relocation,
                };
                ningyo_discovery::save_rules(&store, &rules, now)?;
                println!("Rules saved");
            }
        },
        Command::Watch { command } => match command {
            WatchCommand::Add {
                source,
                token,
                name,
            } => {
                let watch = Watch {
                    source,
                    name: name.unwrap_or_else(|| token.clone()),
                    token,
                };
                feed_url(&watch)?;
                store.add_watch(&watch)?;
                println!("Watch saved");
            }
            WatchCommand::Remove { source, token } => store.remove_watch(source, &token)?,
            WatchCommand::List => {
                for watch in store.watch_list()? {
                    println!("{} {} {}", watch.source.as_str(), watch.token, watch.name);
                }
            }
        },
        Command::Run => {
            let report = run_pass(&store, &HttpFetch::default(), now)?;
            for company in &report.companies {
                println!(
                    "{}: {} fetched, {} new, {} matched",
                    company.company, company.fetched, company.new, company.matched
                );
                for error in &company.errors {
                    eprintln!("{}: {error}", company.company);
                }
            }
            println!(
                "Total: {} fetched, {} new, {} matched",
                report.fetched, report.new, report.matched
            );
            if report.companies.iter().any(|c| !c.errors.is_empty()) {
                return Err("discovery completed with errors".into());
            }
        }
    }
    Ok(())
}
