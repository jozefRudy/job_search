use jobsearch::db::Db;
use jobsearch::language::LanguageService;
use jobsearch::platforms::justjoin::JustjoinScraper;

#[tokio::test]
#[ignore = "hits live JustJoin API"]
async fn fetches_live_justjoin_jobs() -> anyhow::Result<()> {
    let tmp = tempfile::NamedTempFile::new()?;
    let db = Db::open(tmp.path()).await?;
    let scraper = JustjoinScraper::new(LanguageService::new());
    let url = "https://justjoin.it/api/candidate-api/offers?remoteWorkOptions=remote&categories=net&experienceLevels=mid&experienceLevels=senior&withSalary=true&languages=en&sortBy=publishedAt&orderBy=descending";

    let state = scraper.fetch(&db, url, 0).await?;
    assert!(state.checked() > 0, "expected at least one JustJoin job");
    Ok(())
}
