use ningyo_core::{Rules, Salary, Source, Store, Watch, WorkMode};

pub(super) struct Filters {
    saved: Rules,
    pub roles: String,
    pub locations: String,
    pub skipped: String,
    pub mode: WorkMode,
    pub amount: String,
    pub currency: String,
    pub abroad_amount: String,
    pub abroad_currency: String,
    pub prefer_remote: bool,
    pub prefer_relocation: bool,
}

impl From<Rules> for Filters {
    fn from(saved: Rules) -> Self {
        let (amount, currency) = saved.min_salary.as_ref().map_or_else(
            || (String::new(), String::new()),
            |salary| (salary.amount.to_string(), salary.currency.clone()),
        );
        Self {
            abroad_amount: saved
                .min_salary_abroad
                .as_ref()
                .map(|s| s.amount.to_string())
                .unwrap_or_default(),
            abroad_currency: saved
                .min_salary_abroad
                .as_ref()
                .map(|s| s.currency.clone())
                .unwrap_or_default(),
            prefer_remote: saved.prefer_remote,
            prefer_relocation: saved.prefer_relocation,
            roles: saved.roles.join("; "),
            locations: saved.locations.join("; "),
            skipped: saved.skipped_companies.join("; "),
            mode: saved.mode,
            amount,
            currency,
            saved,
        }
    }
}

impl Filters {
    pub fn save(&mut self, store: &Store) -> Result<(), &'static str> {
        let min_salary = salary(&self.amount, &self.currency)?;
        let min_salary_abroad = salary(&self.abroad_amount, &self.abroad_currency)?;
        let rules = Rules {
            roles: list(&self.roles, &self.saved.roles),
            locations: list(&self.locations, &self.saved.locations),
            skipped_companies: list(&self.skipped, &self.saved.skipped_companies),
            mode: self.mode,
            min_salary,
            min_salary_abroad,
            prefer_remote: self.prefer_remote,
            prefer_relocation: self.prefer_relocation,
        };
        ningyo_discovery::save_rules(store, &rules, super::snapshot::now_secs())
            .map_err(|_| "Could not save filters. Try again.")?;
        *self = rules.into();
        Ok(())
    }
}

fn salary(amount: &str, currency: &str) -> Result<Option<Salary>, &'static str> {
    Ok(match (amount.trim(), currency.trim()) {
        ("", "") => None,
        (amount, currency) => {
            let amount = amount
                .parse::<f64>()
                .ok()
                .filter(|amount| amount.is_finite() && *amount >= 0.0)
                .ok_or("Enter a nonnegative salary amount.")?;
            if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_alphabetic()) {
                return Err("Use a 3-letter currency code, e.g. IDR.");
            }
            Some(Salary {
                amount,
                currency: currency.to_ascii_uppercase(),
            })
        }
    })
}

fn list(text: &str, saved: &[String]) -> Vec<String> {
    // Keep values set through the CLI intact if the field was not edited.
    if saved.join("; ") == text {
        return saved.to_vec();
    }
    text.split(';')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) struct BoardForm {
    pub source: Source,
    pub token: String,
    pub name: String,
}

impl Default for BoardForm {
    fn default() -> Self {
        Self {
            source: Source::Greenhouse,
            token: String::new(),
            name: String::new(),
        }
    }
}

impl BoardForm {
    pub fn add(&self, store: &Store, existing: &[Watch]) -> Result<Watch, &'static str> {
        let watch = Watch {
            source: self.source,
            token: self.token.trim().to_owned(),
            name: self.name.trim().to_owned(),
        };
        if watch.name.is_empty() {
            return Err("Enter a company name.");
        }
        if !watch.has_valid_token() {
            return Err("Use the board slug, not the full URL.");
        }
        if existing
            .iter()
            .any(|item| item.source == watch.source && item.token == watch.token)
        {
            return Err("This board is already on your list.");
        }
        store
            .add_watch(&watch)
            .map_err(|_| "Could not add board. Try again.")?;
        Ok(watch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_filters_rematches_recorded_postings_while_paused() {
        use ningyo_core::{Posting, SalaryInterval};
        let store = Store::open_in_memory().unwrap();
        store.set_running(false).unwrap();
        store
            .record_job(
                &Posting {
                    source: Source::Lever,
                    external_id: "saved".into(),
                    company: "Demo".into(),
                    title: "Engineer".into(),
                    location: "Remote".into(),
                    url: "https://example.com".into(),
                    remote: true,
                    relocation: false,
                    mode: WorkMode::Remote,
                    salary_min: Some(100000.0),
                    salary_max: None,
                    salary_currency: Some("USD".into()),
                    salary_interval: SalaryInterval::Year,
                },
                None,
                1,
            )
            .unwrap();
        let mut form = Filters::from(Rules::default());
        form.roles = "Engineer".into();
        form.prefer_remote = true;
        form.save(&store).unwrap();
        assert_eq!(store.list().unwrap().len(), 1);
        assert_eq!(store.list().unwrap()[0].priority, 1);
        form.abroad_amount = "200000".into();
        form.abroad_currency = "USD".into();
        form.save(&store).unwrap();
        assert!(store.list().unwrap().is_empty());
    }

    #[test]
    fn rules_save_and_clear_for_discovery() {
        let store = Store::open_in_memory().unwrap();
        let mut form = Filters::from(Rules::default());
        form.roles = "Engineer ; ; Product Manager".into();
        form.locations = "Jakarta, Indonesia; Bandung".into();
        form.skipped = " Example Corp ".into();
        form.mode = WorkMode::Hybrid;
        form.amount = "15000000".into();
        form.currency = " idr ".into();
        form.abroad_amount = "100000".into();
        form.abroad_currency = "usd".into();
        form.prefer_remote = true;
        form.prefer_relocation = true;
        form.save(&store).unwrap();

        let saved = store.rules().unwrap();
        assert_eq!(saved.roles, ["Engineer", "Product Manager"]);
        assert_eq!(saved.locations, ["Jakarta, Indonesia", "Bandung"]);
        assert_eq!(saved.skipped_companies, ["Example Corp"]);
        assert_eq!(saved.mode, WorkMode::Hybrid);
        assert_eq!(
            saved.min_salary_abroad,
            Some(Salary {
                amount: 100000.0,
                currency: "USD".into()
            })
        );
        assert!(saved.prefer_remote && saved.prefer_relocation);
        assert_eq!(
            saved.min_salary,
            Some(Salary {
                amount: 15_000_000.0,
                currency: "IDR".into()
            })
        );

        let mut reopened = Filters::from(saved);
        assert_eq!(reopened.locations, "Jakarta, Indonesia; Bandung");
        reopened.amount.clear();
        reopened.currency.clear();
        reopened.abroad_amount.clear();
        reopened.abroad_currency.clear();
        reopened.save(&store).unwrap();
        assert_eq!(store.rules().unwrap().min_salary, None);
        assert_eq!(store.rules().unwrap().min_salary_abroad, None);
    }

    #[test]
    fn invalid_salary_leaves_saved_rules_untouched() {
        let store = Store::open_in_memory().unwrap();
        let saved = Rules {
            roles: vec!["Engineer".into()],
            ..Rules::default()
        };
        store.set_rules(&saved).unwrap();
        let mut form = Filters::from(saved.clone());
        form.roles = "Designer".into();
        for (amount, currency) in [
            ("", "USD"),
            ("42", ""),
            ("42", "US$"),
            ("-1", "USD"),
            ("NaN", "USD"),
            ("inf", "USD"),
        ] {
            form.amount = amount.into();
            form.currency = currency.into();
            assert!(form.save(&store).is_err(), "{amount} {currency}");
            assert_eq!(store.rules().unwrap(), saved);
            form.amount.clear();
            form.currency.clear();
            form.abroad_amount = amount.into();
            form.abroad_currency = currency.into();
            assert!(form.save(&store).is_err());
            assert_eq!(store.rules().unwrap(), saved);
            form.abroad_amount.clear();
            form.abroad_currency.clear();
        }
    }

    #[test]
    fn changing_one_filter_preserves_untouched_cli_values() {
        let store = Store::open_in_memory().unwrap();
        let saved = Rules {
            roles: vec!["A; B".into()],
            ..Rules::default()
        };
        store.set_rules(&saved).unwrap();
        let mut form = Filters::from(saved.clone());
        form.mode = WorkMode::Remote;
        form.save(&store).unwrap();
        assert_eq!(store.rules().unwrap().roles, saved.roles);
    }

    #[test]
    fn watch_list_validates_and_distinguishes_sources() {
        let store = Store::open_in_memory().unwrap();
        let mut form = BoardForm {
            name: " Example Corp ".into(),
            token: "https://boards.greenhouse.io/example".into(),
            ..BoardForm::default()
        };
        assert!(form.add(&store, &[]).is_err());
        assert!(store.watch_list().unwrap().is_empty());

        form.token = " example-co_42 ".into();
        let greenhouse = form.add(&store, &[]).unwrap();
        assert_eq!(greenhouse.name, "Example Corp");
        assert_eq!(greenhouse.token, "example-co_42");
        assert!(form.add(&store, &store.watch_list().unwrap()).is_err());

        form.source = Source::Lever;
        let lever = form.add(&store, &store.watch_list().unwrap()).unwrap();
        store
            .remove_watch(greenhouse.source, &greenhouse.token)
            .unwrap();
        assert_eq!(store.watch_list().unwrap(), [lever]);
    }
}
