use crate::model::NewApplication;

/// Placeholder jobs for the UI to show before the real agent feeds the store.
pub fn sample_applications() -> Vec<NewApplication> {
    [
        ("Kopi Studio", "Product Designer", 94),
        ("Northwind Labs", "Backend Engineer", 88),
        ("Bluebird Retail", "Data Analyst", 76),
        ("Mangrove Pay", "Rust Engineer", 97),
        ("Tidal Health", "Frontend Engineer", 81),
        ("Lantern Works", "Support Engineer", 64),
        ("Saffron Cloud", "Platform Engineer", 90),
        ("Quill & Co", "Technical Writer", 71),
    ]
    .into_iter()
    .map(|(company, role, match_pct)| NewApplication {
        company: company.into(),
        role: role.into(),
        match_pct,
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_samples_with_plausible_match() {
        let apps = sample_applications();
        assert_eq!(apps.len(), 8);
        assert!(apps.iter().all(|a| (60..=98).contains(&a.match_pct)));
    }
}
