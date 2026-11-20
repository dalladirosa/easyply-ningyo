//! Local CLI smoke helper: seed through the discovery parser and Store, without HTTP.
use ningyo_core::{Source, Store, Watch};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let db = std::env::args_os().nth(1).ok_or("usage: seed_job <db>")?;
    let store = Store::open(std::path::Path::new(&db))?;
    let watch = Watch {
        source: Source::Lever,
        token: "demo".into(),
        name: "Contoh Systems".into(),
    };
    let body = r#"[{"id":"tailor-smoke","text":"Rust Backend Engineer","hostedUrl":"https://example.com/jobs/rust","categories":{"location":"Jakarta"},"descriptionPlain":"Requirements:\n- Rust services\n- SQL databases\n- Kubernetes\nBenefits:\nFlexible hours"}]"#;
    let (job, text) = ningyo_discovery::parse_postings_with_text(&watch, body)?.remove(0);
    let saved = store
        .record_job(&job, Some(100), 1)?
        .ok_or("smoke job already exists")?;
    store.set_job_text(saved.id, &text)?;
    println!(
        "Seeded application {} via discovery parser",
        saved.application.ok_or("missing application")?.id
    );
    Ok(())
}
