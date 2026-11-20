use ningyo_core::{Posting, Rules, SalaryInterval, Source, Store, StoreError, Watch, WorkMode};
use serde::Deserialize;
use std::time::Duration;

pub fn rematch(store: &Store, now: i64) -> Result<ningyo_core::store::RematchReport, StoreError> {
    store.rematch(None, now, |job, rules| {
        let result = match_job(rules, job);
        result.matched.then_some(result.pct)
    })
}

pub fn save_rules(
    store: &Store,
    rules: &Rules,
    now: i64,
) -> Result<ningyo_core::store::RematchReport, StoreError> {
    store.rematch(Some(rules), now, |job, rules| {
        let result = match_job(rules, job);
        result.matched.then_some(result.pct)
    })
}

#[derive(Deserialize)]
struct GreenhouseFeed {
    jobs: Vec<GreenhouseJob>,
}

#[derive(Deserialize)]
struct GreenhouseJob {
    #[serde(default)]
    content: String,
    id: u64,
    title: String,
    absolute_url: String,
    location: GreenhouseLocation,
    #[serde(default)]
    metadata: Vec<Metadata>,
}

#[derive(Deserialize)]
struct GreenhouseLocation {
    name: String,
}

#[derive(Deserialize)]
struct Metadata {
    name: String,
    value: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LeverJob {
    #[serde(default)]
    description_plain: String,
    #[serde(default)]
    additional_plain: String,
    #[serde(default)]
    opening_plain: String,
    #[serde(default)]
    description_body_plain: String,
    #[serde(default)]
    lists: Vec<LeverList>,
    id: String,
    text: String,
    hosted_url: String,
    categories: LeverCategories,
    #[serde(default)]
    workplace_type: Option<String>,
    salary_range: Option<LeverSalary>,
}

#[derive(Deserialize)]
struct LeverList {
    #[serde(default)]
    text: String,
    #[serde(default)]
    content: String,
}

#[derive(Deserialize)]
struct LeverCategories {
    #[serde(default)]
    location: String,
}

#[derive(Deserialize)]
struct LeverSalary {
    interval: Option<String>,
    min: Option<f64>,
    max: Option<f64>,
    currency: Option<String>,
}

pub fn has_relocation(text: &str) -> bool {
    let text = text.to_lowercase();
    text.contains("relocation") || text.contains("relocate")
}

pub fn in_indonesia(job: &Posting) -> bool {
    let location = job.location.to_lowercase();
    job.salary_currency
        .as_deref()
        .is_some_and(|c| c.eq_ignore_ascii_case("IDR"))
        || [
            "indonesia",
            "jakarta",
            "bandung",
            "surabaya",
            "yogyakarta",
            "bali",
            "denpasar",
            "medan",
            "semarang",
            "tangerang",
            "bekasi",
            "depok",
        ]
        .iter()
        .any(|city| location.contains(city))
}

fn work_mode(location: &str, workplace: &str) -> WorkMode {
    let text = format!("{workplace} {location}").to_lowercase();
    if text.contains("hybrid") {
        WorkMode::Hybrid
    } else if text.contains("remote") {
        WorkMode::Remote
    } else if text.contains("onsite") || text.contains("on-site") || text.contains("on site") {
        WorkMode::Onsite
    } else {
        WorkMode::Any
    }
}

pub fn parse_postings(watch: &Watch, body: &str) -> Result<Vec<Posting>, String> {
    Ok(parse_postings_with_text(watch, body)?
        .into_iter()
        .map(|(job, _)| job)
        .collect())
}

fn plain_text(html: &str) -> String {
    if html.trim_start().starts_with("&lt;") {
        let decoded = text_from_html(html);
        text_from_html(&decoded)
    } else {
        text_from_html(html)
    }
}

fn text_from_html(html: &str) -> String {
    let fragment = scraper::Html::parse_fragment(html);
    fragment
        .root_element()
        .descendants()
        .filter_map(|node| {
            let text = node.value().as_text()?;
            if node.ancestors().any(|parent| {
                parent
                    .value()
                    .as_element()
                    .is_some_and(|el| matches!(el.name(), "script" | "style"))
            }) {
                None
            } else {
                Some(text.text.as_ref())
            }
        })
        .collect::<Vec<&str>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn parse_postings_with_text(
    watch: &Watch,
    body: &str,
) -> Result<Vec<(Posting, String)>, String> {
    match watch.source {
        Source::Greenhouse => {
            let feed: GreenhouseFeed = serde_json::from_str(body).map_err(|e| e.to_string())?;
            Ok(feed
                .jobs
                .into_iter()
                .map(|job| {
                    let workplace = job
                        .metadata
                        .iter()
                        .filter(|m| m.name.to_lowercase().contains("workplace"))
                        .filter_map(|m| m.value.as_str())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let mode = work_mode(&job.location.name, &workplace);
                    let description = plain_text(&job.content);
                    (
                        Posting {
                            source: watch.source,
                            external_id: job.id.to_string(),
                            company: watch.name.clone(),
                            title: job.title,
                            location: job.location.name,
                            url: job.absolute_url,
                            remote: mode == WorkMode::Remote,
                            relocation: has_relocation(&job.content),
                            mode,
                            salary_min: None,
                            salary_max: None,
                            salary_currency: None,
                            salary_interval: SalaryInterval::Year,
                        },
                        description,
                    )
                })
                .collect())
        }
        Source::Lever => {
            let jobs: Vec<LeverJob> = serde_json::from_str(body).map_err(|e| e.to_string())?;
            Ok(jobs
                .into_iter()
                .map(|job| {
                    let description = [
                        job.opening_plain.as_str(),
                        job.description_plain.as_str(),
                        job.description_body_plain.as_str(),
                        job.additional_plain.as_str(),
                    ]
                    .into_iter()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned)
                    .chain(
                        job.lists
                            .iter()
                            .map(|list| plain_text(&format!("{} {}", list.text, list.content))),
                    )
                    .filter(|s| !s.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                    let relocation = [
                        &job.description_plain,
                        &job.additional_plain,
                        &job.opening_plain,
                        &job.description_body_plain,
                    ]
                    .into_iter()
                    .any(|s| has_relocation(s))
                        || job.lists.iter().any(|list| {
                            has_relocation(&list.text) || has_relocation(&list.content)
                        });
                    let mode = work_mode(
                        &job.categories.location,
                        job.workplace_type.as_deref().unwrap_or(""),
                    );
                    let (salary_min, salary_max, salary_currency, salary_interval) = job
                        .salary_range
                        .map(|s| {
                            (
                                s.min,
                                s.max,
                                s.currency,
                                SalaryInterval::from_feed(s.interval.as_deref().unwrap_or("")),
                            )
                        })
                        .unwrap_or_default();
                    (
                        Posting {
                            source: watch.source,
                            external_id: job.id,
                            company: watch.name.clone(),
                            title: job.text,
                            location: job.categories.location,
                            url: job.hosted_url,
                            remote: mode == WorkMode::Remote,
                            relocation,
                            mode,
                            salary_min,
                            salary_max,
                            salary_currency,
                            salary_interval,
                        },
                        description,
                    )
                })
                .collect())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchResult {
    pub matched: bool,
    pub pct: u8,
    pub reasons: Vec<String>,
}

pub fn match_job(rules: &Rules, job: &Posting) -> MatchResult {
    let mut criteria = Vec::new();
    let mut reasons = Vec::new();
    let mut matched = true;
    let mut check = |name: &str, result: Option<bool>| {
        criteria.push(result == Some(true));
        match result {
            Some(true) => reasons.push(format!("{name}: confirmed")),
            Some(false) => {
                matched = false;
                reasons.push(format!("{name}: does not match"));
            }
            None => reasons.push(format!("{name}: unknown")),
        }
    };
    if !rules.skipped_companies.is_empty() {
        check(
            "company",
            Some(
                !rules
                    .skipped_companies
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(&job.company)),
            ),
        );
    }
    if !rules.roles.is_empty() {
        check(
            "role",
            Some(
                rules
                    .roles
                    .iter()
                    .any(|s| job.title.to_lowercase().contains(&s.to_lowercase())),
            ),
        );
    }
    if !rules.locations.is_empty() {
        let remote_allowed = matches!(rules.mode, WorkMode::Any | WorkMode::Remote);
        check(
            "location",
            Some(if job.remote {
                remote_allowed
            } else {
                rules
                    .locations
                    .iter()
                    .any(|s| job.location.to_lowercase().contains(&s.to_lowercase()))
            }),
        );
    }
    if rules.mode != WorkMode::Any {
        check(
            "work mode",
            (job.mode != WorkMode::Any).then_some(job.mode == rules.mode),
        );
    }
    let domestic = in_indonesia(job);
    let minimum = if domestic {
        &rules.min_salary
    } else {
        &rules.min_salary_abroad
    };
    if let Some(min) = minimum {
        let salary = if job
            .salary_currency
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case(&min.currency))
        {
            job.salary_min.or(job.salary_max).map(|amount| {
                job.salary_interval.annual(amount)
                    >= if domestic {
                        SalaryInterval::Month.annual(min.amount)
                    } else {
                        min.amount
                    }
            })
        } else {
            None
        };
        check("salary", salary);
    }
    let pct = if criteria.is_empty() {
        100
    } else {
        (criteria.iter().filter(|&&v| v).count() * 100 / criteria.len()) as u8
    };
    MatchResult {
        matched,
        pct,
        reasons,
    }
}

pub trait Fetch {
    fn get(&self, url: &str) -> Result<String, String>;
}

pub struct HttpFetch {
    agent: ureq::Agent,
}

impl Default for HttpFetch {
    fn default() -> Self {
        Self {
            agent: ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(10))
                .timeout(Duration::from_secs(30))
                .build(),
        }
    }
}

impl Fetch for HttpFetch {
    fn get(&self, url: &str) -> Result<String, String> {
        self.agent
            .get(url)
            .call()
            .map_err(|e| e.to_string())?
            .into_string()
            .map_err(|e| e.to_string())
    }
}

pub fn feed_url(watch: &Watch) -> Result<String, String> {
    if !watch.has_valid_token() {
        return Err("board token must contain only letters, digits, hyphens or underscores".into());
    }
    Ok(match watch.source {
        Source::Greenhouse => format!(
            "https://boards-api.greenhouse.io/v1/boards/{}/jobs?content=true",
            watch.token
        ),
        Source::Lever => format!("https://api.lever.co/v0/postings/{}?mode=json", watch.token),
    })
}

#[derive(Debug, Default)]
pub struct CompanyReport {
    pub company: String,
    pub fetched: usize,
    pub new: usize,
    pub matched: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Default)]
pub struct PassReport {
    pub fetched: usize,
    pub new: usize,
    pub matched: usize,
    pub companies: Vec<CompanyReport>,
}

pub fn run_pass(store: &Store, fetcher: &impl Fetch, now: i64) -> Result<PassReport, StoreError> {
    let mut report = PassReport::default();
    if !store.is_running()? {
        return Ok(report);
    }
    let rules = store.rules()?;
    for watch in store.watch_list()? {
        let mut company = CompanyReport {
            company: watch.name.clone(),
            ..CompanyReport::default()
        };
        let jobs = feed_url(&watch)
            .and_then(|url| fetcher.get(&url))
            .and_then(|body| parse_postings_with_text(&watch, &body));
        match jobs {
            Err(error) => company.errors.push(error),
            Ok(jobs) => {
                company.fetched = jobs.len();
                for (job, description) in jobs {
                    let result = match_job(&rules, &job);
                    match store.record_job(&job, result.matched.then_some(result.pct), now) {
                        Ok(Some(recorded)) => {
                            company.new += 1;
                            company.matched += usize::from(result.matched);
                            if !description.trim().is_empty() {
                                if let Err(error) = store.set_job_text(recorded.id, &description) {
                                    company.errors.push(error.to_string());
                                }
                            }
                        }
                        Ok(None) => {
                            let fill = (|| -> Result<(), StoreError> {
                                if let Some(id) = store.job_id(job.source, &job.external_id)? {
                                    if !description.trim().is_empty()
                                        && store
                                            .job_text(id)?
                                            .is_none_or(|text| text.trim().is_empty())
                                    {
                                        store.set_job_text(id, &description)?;
                                    }
                                }
                                Ok(())
                            })();
                            if let Err(error) = fill {
                                company.errors.push(error.to_string());
                            }
                        }
                        Err(error) => company.errors.push(error.to_string()),
                    }
                }
            }
        }
        report.fetched += company.fetched;
        report.new += company.new;
        report.matched += company.matched;
        report.companies.push(company);
    }
    Ok(report)
}
