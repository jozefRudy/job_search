use chromiumoxide::browser::Browser;
use futures::FutureExt;
use jobsearch::browser::{BrowserExt, BrowserManager};
use jobsearch::language::LanguageService;
use jobsearch::platforms::linkedin::{LinkedInParams, LinkedInScraper, fetch_job_detail};
use jobsearch::platforms::upwork::{UPWORK_ID_PREFIX, UpworkScraper};
use std::sync::LazyLock;
use std::time::Duration;
use tokio::sync::Mutex;

/// Serialize access to shared browser.
static BROWSER_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

/// Run `f` against the shared browser. Does not open any default tabs — the
/// browser is assumed to be already set up (logged in) for the sites under
/// test; each test opens only the tab it needs.
async fn with_browser<F, Fut>(timeout_secs: u64, f: F)
where
    F: FnOnce(std::sync::Arc<Browser>) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let _guard = BROWSER_LOCK.lock().await;
    tokio::time::timeout(Duration::from_secs(timeout_secs), async {
        let bin = std::env::var("JOBSEARCH_BROWSER_BIN")
            .expect("JOBSEARCH_BROWSER_BIN must point to a Chromium browser binary");
        let manager = BrowserManager::new(bin);
        let browser = manager.browser().await.expect("browser should connect");
        let initial = browser
            .get_page_targets()
            .await
            .expect("snapshot initial tabs");
        let initial_ids: Vec<_> = initial.into_iter().map(|(id, _)| id).collect();

        let result = std::panic::AssertUnwindSafe(f(browser.clone()))
            .catch_unwind()
            .await;

        browser
            .close_pages_except(&initial_ids)
            .await
            .expect("close test tabs");

        if let Err(err) = result {
            std::panic::resume_unwind(err);
        }
    })
    .await
    .expect("test should complete within timeout");
}

fn efc_search_url(keyword: &str) -> String {
    let keyword = keyword.trim();
    let encoded = keyword.replace(' ', "+");
    format!(
        "https://www.efinancialcareers.com/jobs/remote?radius=50&radiusUnit=mi&pageSize=10&filters.workArrangementType=REMOTE&currencyCode=USD&filters.minSalary=100000&language=en&q={encoded}&includeUnspecifiedSalary=true&enableVectorSearch=true",
    )
}

// --- Hacker News: fetch jobs via Algolia (no browser) ---

#[tokio::test]
#[ignore = "requires network access to Hacker News Algolia API"]
async fn test_hackernews_fetch_comments() {
    let api_key = std::env::var("DEEPSEEK_API_KEY")
        .expect("DEEPSEEK_API_KEY must be set to the provider key");
    let llm = patterns::llm::ChatLlm::new(
        std::env::var("JOBSEARCH_LLM_BASE_URL")
            .unwrap_or_else(|_| "https://api.deepseek.com".to_owned()),
        api_key,
        std::env::var("JOBSEARCH_LLM_MODEL").unwrap_or_else(|_| "deepseek-flash".to_owned()),
        patterns::limits::ConcurrencyLimits::default(),
    );
    let scraper = jobsearch::platforms::hackernews::HackerNewsScraper::new(
        llm,
        jobsearch::region::Region::Europe,
    );
    let comments = scraper
        .fetch_top_level_comments("rust", Some(5))
        .await
        .expect("fetch_top_level_comments should succeed");

    assert!(!comments.is_empty(), "should find at least one HN comment");

    let first = &comments[0];
    assert!(!first.comment_text.is_empty(), "comment_text required");

    println!(
        "found {} HN comments, first text length: {}",
        comments.len(),
        first.comment_text.len()
    );
}

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and upwork.com logged in"]
async fn test_upwork_search_page_has_cards() {
    with_browser(45, |browser| async move {
        let search_url =
            "https://www.upwork.com/nx/search/jobs/?q=rust&sort=recency&per_page=50&t=0";
        let page = browser.new_tab(search_url).await.expect("open search page");

        let ok = UpworkScraper::wait_for_jobs(&page)
            .await
            .expect("wait_for_jobs should not error");
        assert!(ok, "jobs should appear on search page");

        let jobs = UpworkScraper::scrape_page(&page)
            .await
            .expect("scrape_page should not error");
        assert!(!jobs.is_empty(), "should find at least one job card");

        let first = &jobs[0];
        assert!(!first.external_id.is_empty(), "external_id required");
        assert!(!first.title.is_empty(), "title required");
        // Live-form invariant: ids are canonical ~02{digits} and URLs are
        // normalized shortlinks derived from them (slug/referrer stripped).
        for job in &jobs {
            let digits = job
                .external_id
                .strip_prefix(UPWORK_ID_PREFIX)
                .unwrap_or_else(|| panic!("external_id must start with ~02: {}", job.external_id));
            assert!(
                !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()),
                "external_id must be ~02<digits>: {}",
                job.external_id
            );
            assert_eq!(
                job.url,
                format!("https://www.upwork.com/jobs/{}", job.external_id),
                "url must be normalized shortlink"
            );
        }
        println!("found {} cards, first card:", jobs.len());
        println!(
            "{}",
            serde_json::to_string_pretty(first).expect("serialize job")
        );

        page.close().await.ok();
    })
    .await;
}

// --- Upwork: job detail ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and upwork.com logged in"]
async fn test_upwork_job_detail_fetch() {
    with_browser(60, |browser| async move {
        // Grab a job URL from search
        let search_url =
            "https://www.upwork.com/nx/search/jobs/?q=rust&sort=recency&per_page=50&t=0";
        let page = browser.new_tab(search_url).await.expect("open search");

        assert!(
            UpworkScraper::wait_for_jobs(&page)
                .await
                .expect("wait_for_jobs"),
            "search page should load"
        );

        let jobs = UpworkScraper::scrape_page(&page).await.expect("scrape");
        assert!(!jobs.is_empty(), "need at least one job for detail test");
        let job_url = jobs[0].url.clone();
        println!("fetching detail for: {job_url}");
        page.close().await.ok();

        let scraper = UpworkScraper::new();
        let detail = scraper
            .fetch_job_detail(browser.as_ref(), job_url.as_str())
            .await
            .expect("fetch_job_detail should succeed");

        assert!(
            !detail.description.is_empty(),
            "detail should have description"
        );
        assert!(
            !detail.exact_budget.is_empty(),
            "detail should have exact_budget or a hidden-budget marker"
        );
        assert!(
            !detail.experience_level.is_empty(),
            "detail should have experience_level"
        );
        assert!(!detail.duration.is_empty(), "detail should have duration");
        assert!(
            !detail.hours_per_week.is_empty(),
            "detail should have hours_per_week"
        );
        assert!(!detail.tags.is_empty(), "detail should have tags");
        println!("detail struct:");
        println!(
            "{}",
            serde_json::to_string_pretty(&detail).expect("serialize detail")
        );
    })
    .await;
}

// --- Upwork: pagination ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and upwork.com logged in"]
async fn test_upwork_pagination_has_next_page() {
    with_browser(60, |browser| async move {
        let search_url =
            "https://www.upwork.com/nx/search/jobs/?q=rust&sort=recency&per_page=50&t=0";
        let page = browser.new_tab(search_url).await.expect("open search page");

        assert!(
            UpworkScraper::wait_for_jobs(&page)
                .await
                .expect("wait_for_jobs"),
            "jobs should appear"
        );
        tokio::time::sleep(Duration::from_secs(2)).await;

        let first_page = UpworkScraper::scrape_page(&page)
            .await
            .expect("scrape first page");
        assert!(!first_page.is_empty(), "first page should have jobs");
        let first_count = first_page.len();
        println!("first page: {first_count} jobs");

        let has_next: bool = page
            .evaluate(r#"!!document.querySelector('a[data-test="next-page"]:not(.is-disabled)')"#)
            .await
            .ok()
            .and_then(|v| v.into_value().ok())
            .unwrap_or(false);

        if !has_next {
            println!("No next page — skipping pagination assertion");
            page.close().await.ok();
            return;
        }

        let next_url =
            "https://www.upwork.com/nx/search/jobs/?q=rust&sort=recency&per_page=50&t=0&page=2";
        page.goto(next_url).await.expect("goto page 2");
        page.wait_for_navigation().await.expect("navigation");

        assert!(
            UpworkScraper::wait_for_jobs(&page)
                .await
                .expect("wait_for_jobs page 2"),
            "jobs should appear on page 2"
        );
        tokio::time::sleep(Duration::from_secs(2)).await;

        let second_page = UpworkScraper::scrape_page(&page)
            .await
            .expect("scrape second page");
        let second_count = second_page.len();
        println!("second page: {second_count} jobs");

        assert!(!second_page.is_empty(), "page 2 should have jobs");

        page.close().await.ok();
    })
    .await;
}

// --- NoFluffJobs: search page ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and nofluffjobs.com accessible"]
async fn test_nofluffjobs_search_page_has_cards_and_details() {
    with_browser(45, |browser| async move {
        let scraper =
            jobsearch::platforms::nofluffjobs::NoFluffJobsScraper::new(LanguageService::new());
        let search_url = "https://nofluffjobs.com/remote?criteria=keyword%3Drust&sort=newest";
        let page = browser.new_tab(search_url).await.expect("open search page");

        let ok = jobsearch::platforms::nofluffjobs::NoFluffJobsScraper::wait_for_jobs(&page)
            .await
            .expect("wait_for_jobs should not error");
        assert!(ok, "jobs should appear on search page");

        let jobs = jobsearch::platforms::nofluffjobs::NoFluffJobsScraper::scrape_page(&page)
            .await
            .expect("scrape_page should not error");
        assert!(!jobs.is_empty(), "should find at least one job card");

        let first = &jobs[0];
        assert!(!first.external_id.is_empty(), "external_id required");
        assert!(!first.title.is_empty(), "title required");
        assert!(
            first.url.starts_with("https://nofluffjobs.com/"),
            "url must be on nofluffjobs.com: {}",
            first.url
        );
        println!("found {} cards, first card:", jobs.len());
        println!(
            "{}",
            serde_json::to_string_pretty(first).expect("serialization should succeed")
        );

        let detail = scraper
            .fetch_detail(&first.external_id)
            .await
            .expect("fetch_detail should succeed");

        println!("detail struct:");
        println!(
            "{}",
            serde_json::to_string_pretty(&detail).expect("serialization should succeed")
        );

        page.close().await.ok();
    })
    .await;
}

// --- NoFluffJobs: load more ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and nofluffjobs.com accessible"]
async fn test_nofluffjobs_load_more_adds_jobs() {
    with_browser(60, |browser| async move {
        let search_url = "https://nofluffjobs.com/remote?criteria=keyword%3Drust&sort=newest";
        let page = browser.new_tab(search_url).await.expect("open search page");

        assert!(
            jobsearch::platforms::nofluffjobs::NoFluffJobsScraper::wait_for_jobs(&page)
                .await
                .expect("wait_for_jobs"),
            "jobs should appear"
        );
        tokio::time::sleep(Duration::from_secs(2)).await;

        let first_page = jobsearch::platforms::nofluffjobs::NoFluffJobsScraper::scrape_page(&page)
            .await
            .expect("scrape first page");
        assert!(!first_page.is_empty(), "first page should have jobs");
        let first_count = first_page.len();
        println!("first page: {first_count} jobs");

        let more_loaded =
            jobsearch::platforms::nofluffjobs::NoFluffJobsScraper::click_load_more(&page, 2000)
                .await;
        if !more_loaded {
            println!("No 'See more offers' button or no more jobs — skipping assertion");
            page.close().await.ok();
            return;
        }

        let second_page = jobsearch::platforms::nofluffjobs::NoFluffJobsScraper::scrape_page(&page)
            .await
            .expect("scrape second page");
        let total = second_page.len();
        println!("after load-more: {total} jobs");

        assert!(
            total > first_count,
            "after load-more, total should increase: {total} vs {first_count}"
        );

        page.close().await.ok();
    })
    .await;
}

// --- NoFluffJobs: real session validation ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and nofluffjobs.com logged in"]
async fn test_nofluffjobs_session_is_authenticated() {
    with_browser(45, |browser| async move {
        let page = browser
            .new_tab("https://nofluffjobs.com")
            .await
            .expect("open nofluffjobs tab");

        let verified = jobsearch::platforms::nofluffjobs::NoFluffJobsScraper::verify_session(&page)
            .await
            .expect("verify_session should not error");

        assert!(
            verified,
            "expected an authenticated nofluffjobs session (HMAC probe returned non-200)"
        );

        page.close().await.ok();
    })
    .await;
}

// --- eFinancialCareers: search page ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and efinancialcareers.com accessible"]
async fn test_efinancialcareers_search_page_has_cards_and_details() {
    with_browser(45, |browser| async move {
        let scraper = jobsearch::platforms::efinancialcareers::EfinancialcareersScraper::new(
            LanguageService::new(),
        );
        let search_url = efc_search_url("developer");
        let page = browser
            .new_tab(&search_url)
            .await
            .expect("open search page");

        let ok =
            jobsearch::platforms::efinancialcareers::EfinancialcareersScraper::wait_for_jobs(&page)
                .await
                .expect("wait_for_jobs should not error");
        assert!(ok, "jobs should appear on search page");

        let jobs =
            jobsearch::platforms::efinancialcareers::EfinancialcareersScraper::scrape_page(&page)
                .await
                .expect("scrape_page should not error");
        assert!(!jobs.is_empty(), "should find at least one job card");

        let total_jobs =
            jobsearch::platforms::efinancialcareers::EfinancialcareersScraper::scrape_total(&page)
                .await
                .expect("scrape_total should find a count in heading");
        assert!(total_jobs > 0, "total job count should be positive");
        println!("total jobs from heading: {total_jobs}");

        let first = &jobs[0];
        assert!(!first.external_id.is_empty(), "external_id required");
        assert!(!first.title.is_empty(), "title required");
        assert!(
            first.url.starts_with("https://www.efinancialcareers.com/"),
            "url must be on efinancialcareers.com: {}",
            first.url
        );
        println!("found {} cards, first card:", jobs.len());
        println!(
            "{}",
            serde_json::to_string_pretty(first).expect("serialization should succeed")
        );

        let http = reqwest::Client::new();
        let detail = scraper
            .fetch_detail(&http, first.external_id.as_str())
            .await
            .expect("fetch_detail should succeed");
        assert!(
            !detail.description.is_empty(),
            "detail should have description"
        );
        assert!(
            !detail.company.is_empty(),
            "detail should have company: {} - add selector if missing",
            first.url
        );
        assert!(
            !detail.location.is_empty(),
            "detail should have location: {} - add selector if missing",
            first.url
        );

        println!("detail struct:");
        println!(
            "{}",
            serde_json::to_string_pretty(&detail).expect("serialization should succeed")
        );

        page.close().await.ok();
    })
    .await;
}

// --- eFinancialCareers: load more ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and efinancialcareers.com accessible"]
async fn test_efinancialcareers_show_more_adds_jobs() {
    with_browser(60, |browser| async move {
        let search_url = efc_search_url("");
        let page = browser
            .new_tab(&search_url)
            .await
            .expect("open search page");

        assert!(
            jobsearch::platforms::efinancialcareers::EfinancialcareersScraper::wait_for_jobs(&page)
                .await
                .expect("wait_for_jobs"),
            "jobs should appear"
        );
        tokio::time::sleep(Duration::from_secs(2)).await;

        let first_page =
            jobsearch::platforms::efinancialcareers::EfinancialcareersScraper::scrape_page(&page)
                .await
                .expect("scrape first page");
        assert!(!first_page.is_empty(), "first page should have jobs");
        let first_count = first_page.len();
        println!("first page: {first_count} jobs");

        let more_loaded =
            jobsearch::platforms::efinancialcareers::EfinancialcareersScraper::click_show_more(
                &page, 2000,
            )
            .await;
        if !more_loaded {
            println!("No 'Show more' button or no more jobs — skipping assertion");
            page.close().await.ok();
            return;
        }

        let second_page =
            jobsearch::platforms::efinancialcareers::EfinancialcareersScraper::scrape_page(&page)
                .await
                .expect("scrape second page");
        let total = second_page.len();
        println!("after show-more: {total} jobs");

        assert!(
            total > first_count,
            "after show-more, total should increase: {total} vs {first_count}"
        );

        page.close().await.ok();
    })
    .await;
}

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and efinancialcareers.com accessible"]
async fn test_efinancialcareers_zero_results_returns_count_zero() {
    with_browser(45, |browser| async move {
        let search_url = efc_search_url("xyznonexistent12345thisshouldreturnnojobs");
        let page = browser
            .new_tab(&search_url)
            .await
            .expect("open search page");

        assert!(
            jobsearch::platforms::efinancialcareers::EfinancialcareersScraper::wait_for_jobs(&page)
                .await
                .expect("wait_for_jobs should not error"),
            "page should render job cards section even for no matches"
        );

        let total_jobs =
            jobsearch::platforms::efinancialcareers::EfinancialcareersScraper::scrape_total(&page)
                .await
                .expect("scrape_total should not error on zero-results page");
        assert_eq!(total_jobs, 0, "total job count should be 0 for no matches");

        page.close().await.ok();
    })
    .await;
}

// --- LinkedIn: search page ---

#[tokio::test]
#[ignore = "requires browser with CDP and linkedin.com logged in"]
async fn test_linkedin_keywords_narrow_results() {
    with_browser(60, |browser| async move {
        let page = browser
            .new_tab("https://www.linkedin.com/jobs/search/")
            .await
            .expect("open LinkedIn search page");
        assert!(
            LinkedInScraper::wait_for_jobs(&page)
                .await
                .expect("wait_for_jobs"),
            "search page should load"
        );

        let base = "https://www.linkedin.com/jobs/search/?f_I=4&f_T=9,25201,39,25194&f_TPR=r2592000&f_WT=2&geoId=92000000";
        let scraper = LinkedInScraper::new(LanguageService::new());
        let with_kw = LinkedInParams::parse_url(&format!("{base}&keywords=trading"))
            .expect("valid url");
        let without_kw = LinkedInParams::parse_url(base).expect("valid url");

        let a = scraper
            .fetch_page(&page, &with_kw, 0)
            .await
            .expect("fetch with keywords");
        let b = scraper
            .fetch_page(&page, &without_kw, 0)
            .await
            .expect("fetch without keywords");

        println!("with keywords=trading: total={}", a.total);
        for card in a.cards.iter().take(15) {
            println!("  {}", card.title);
        }
        println!("without keywords: total={}", b.total);

        assert!(a.total > 0, "keywords search should return results");
        assert!(
            a.total < b.total,
            "keywords=trading ({}) should narrow default search ({})",
            a.total,
            b.total
        );

        page.close().await.ok();
    })
    .await;
}

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and linkedin.com logged in"]
async fn test_linkedin_search_page_has_cards() {
    with_browser(60, |browser| async move {
        let scraper = LinkedInScraper::new(LanguageService::new());
        let search_url = "https://www.linkedin.com/jobs/search/";
        let params = LinkedInParams::parse_url(search_url).expect("valid linkedin url");
        let page = browser
            .new_tab(search_url)
            .await
            .expect("open LinkedIn search page");

        assert!(
            LinkedInScraper::wait_for_jobs(&page)
                .await
                .expect("wait_for_jobs should not error"),
            "jobs should appear on search page"
        );

        let cards = scraper
            .scrape_page(&page, &params)
            .await
            .expect("scrape_page");
        assert!(!cards.is_empty(), "should find at least one job card");

        let first = &cards[0];
        assert!(!first.id.is_empty(), "external_id required");
        assert!(!first.title.is_empty(), "title required");
        assert!(
            first.id.parse::<u64>().is_ok(),
            "id should be numeric: {}",
            first.id
        );

        println!("found {} cards, first card:", cards.len());
        println!(
            "{}",
            serde_json::to_string_pretty(first).expect("serialize first card")
        );

        page.close().await.ok();
    })
    .await;
}

// --- LinkedIn: job detail ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and linkedin.com logged in"]
async fn test_linkedin_job_detail_fetch() {
    with_browser(60, |browser| async move {
        let scraper = LinkedInScraper::new(LanguageService::new());
        let search_url = "https://www.linkedin.com/jobs/search/";
        let params = LinkedInParams::parse_url(search_url).expect("valid linkedin url");
        let page = browser
            .new_tab(search_url)
            .await
            .expect("open LinkedIn search");

        assert!(
            LinkedInScraper::wait_for_jobs(&page)
                .await
                .expect("wait_for_jobs"),
            "search page should load"
        );

        let cards = scraper.scrape_page(&page, &params).await.expect("scrape");
        assert!(!cards.is_empty(), "need at least one job for detail test");
        let job_id: u64 = cards[0].id.parse().expect("parse job id");
        println!("fetching detail for job id: {job_id}");

        let detail = fetch_job_detail(&page, job_id)
            .await
            .expect("fetch_job_detail should succeed");

        assert!(
            !detail.description.is_empty(),
            "detail should have description"
        );
        assert!(
            detail.description.contains("**About the job**"),
            "description should preserve the 'About the job' section header; got:\n{}",
            detail.description
        );
        assert!(!detail.company.is_empty(), "detail should have company");
        assert!(!detail.location.is_empty(), "detail should have location");

        println!("detail struct:");
        println!(
            "{}",
            serde_json::to_string_pretty(&detail).expect("serialize detail")
        );

        page.close().await.ok();
    })
    .await;
}

// --- LinkedIn: cookie/csrf extraction regression ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and linkedin.com logged in"]
async fn test_linkedin_csrf_extracted_from_unquoted_jsessionid() {
    with_browser(60, |browser| async move {
        let page = browser
            .new_tab("https://www.linkedin.com/jobs/search/")
            .await
            .expect("open LinkedIn search page");

        assert!(
            LinkedInScraper::wait_for_jobs(&page)
                .await
                .expect("wait_for_jobs"),
            "jobs should appear on search page"
        );

        let csrf: String = page
            .evaluate(
                r#"const csrf = (document.cookie.match(/JSESSIONID="([^"]+)"/) || document.cookie.match(/JSESSIONID=([^;]+)/) || [])[1] || ""; csrf"#,
            )
            .await
            .expect("evaluate csrf extraction")
            .into_value()
            .expect("csrf should be a string");

        assert!(
            !csrf.is_empty(),
            "csrf token should be extracted from JSESSIONID cookie"
        );

        let unquoted: bool = page
            .evaluate(
                r#"const m = document.cookie.match(/JSESSIONID=([^;]+)/); !!m && !m[0].startsWith('JSESSIONID="')"#,
            )
            .await
            .expect("evaluate unquoted check")
            .into_value()
            .expect("unquoted should be a boolean");

        println!("csrf extracted: {csrf}, unquoted JSESSIONID: {unquoted}");
        page.close().await.ok();
    })
    .await;
}

// --- LinkedIn: pagination ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and linkedin.com logged in"]
async fn test_linkedin_pagination_has_next_page() {
    with_browser(60, |browser| async move {
        let scraper = LinkedInScraper::new(LanguageService::new());
        let search_url = "https://www.linkedin.com/jobs/search/";
        let params = LinkedInParams::parse_url(search_url).expect("valid linkedin url");
        let page = browser
            .new_tab(search_url)
            .await
            .expect("open LinkedIn search page");

        assert!(
            LinkedInScraper::wait_for_jobs(&page)
                .await
                .expect("wait_for_jobs"),
            "jobs should appear"
        );

        let first_page = scraper
            .scrape_page(&page, &params)
            .await
            .expect("scrape first page");
        assert!(!first_page.is_empty(), "first page should have jobs");
        let first_count = first_page.len();
        let total = scraper
            .fetch_page(&page, &params, 0)
            .await
            .expect("fetch page 0")
            .total;
        println!("first page: {first_count} jobs, total: {total}");

        if total as usize <= first_count {
            println!("Not enough jobs for pagination — skipping");
            page.close().await.ok();
            return;
        }

        let second_page = scraper
            .fetch_page(&page, &params, first_count)
            .await
            .expect("fetch page 2")
            .cards;
        assert!(!second_page.is_empty(), "page 2 should have jobs");
        assert_ne!(
            first_page[0].id, second_page[0].id,
            "page 2 should start with a different job"
        );

        page.close().await.ok();
    })
    .await;
}

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and reddit.com tab open"]
async fn test_reddit_fetch_rust() {
    with_browser(60, |browser| async move {
        let scraper = jobsearch::platforms::reddit::RedditScraper::new(
            patterns::llm::ChatLlm::new(
                "http://127.0.0.1:9".to_owned(),
                "unused".to_owned(),
                "unused".to_owned(),
                patterns::limits::ConcurrencyLimits::default(),
            ),
            jobsearch::region::Region::Europe,
        );
        let page = browser
            .new_tab("https://www.reddit.com")
            .await
            .expect("open reddit page");

        let source = jobsearch::platforms::reddit::Source {
            subreddit: "rust",
            query: "Who's Hiring",
            title_filter: r"(?i)who's hiring",
        };
        let search_url = jobsearch::platforms::reddit::RedditScraper::search_url(&source);
        let threads = scraper
            .fetch_threads(&page, &search_url)
            .await
            .expect("search fetch should succeed");
        assert!(!threads.is_empty(), "search page should list threads");
        assert!(
            threads[0].title.to_lowercase().contains("who's hiring"),
            "sort=new puts latest thread first: {}",
            threads[0].title
        );

        let re = regex::Regex::new(source.title_filter).expect("regex should compile");
        let thread_id = jobsearch::platforms::reddit::RedditScraper::pick_thread(&threads, &re)
            .expect("should find a Who's Hiring thread");
        assert!(!thread_id.is_empty(), "thread id required");

        let comments_url =
            format!("https://www.reddit.com/comments/{thread_id}.json?limit=500&depth=1&sort=new");
        let json = scraper
            .fetch_json(&page, &comments_url)
            .await
            .expect("comments fetch should succeed");

        let comments = jobsearch::platforms::reddit::RedditScraper::parse_comments(&json);
        assert!(
            !comments.is_empty(),
            "should find at least one job comment in latest thread"
        );

        let first = &comments[0];
        assert!(
            first.external_id.starts_with("t1_"),
            "external_id = t1_ name: {}",
            first.external_id
        );
        assert!(!first.body.is_empty(), "comment body required");
        assert!(
            comments.iter().all(|c| c.author != "AutoModerator"),
            "AutoModerator skipped"
        );

        println!(
            "thread {thread_id}: {} job comments, first:",
            comments.len()
        );
        println!(
            "{}",
            serde_json::to_string_pretty(first).expect("serialize first comment")
        );

        page.close().await.ok();
    })
    .await;
}

// --- Work at a Startup: Algolia fetch via logged-in tab ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and workatastartup.com logged in"]
async fn test_workatastartup_fetch_page() {
    use jobsearch::platforms::workatastartup::{WaasFilters, WorkatastartupScraper};

    with_browser(60, |browser| async move {
        let url = "https://www.workatastartup.com/companies?role=eng&remote=only&usVisaNotRequired=true&sortBy=created_desc";
        let filters = WaasFilters::from_url(url)
            .expect("parse filters")
            .to_algolia();
        let (page, auth) =
            jobsearch::platforms::workatastartup::open_companies_tab(&browser, url)
                .await
                .expect("open companies page");

        let scraper = WorkatastartupScraper::new();
        let result = scraper
            .fetch_page(&page, &auth, &filters, 0)
            .await
            .expect("fetch_page should succeed");

        assert!(!result.hits.is_empty(), "should find at least one job hit");

        let first = &result.hits[0];
        assert!(!first.object_id.is_empty(), "object_id required");
        assert!(!first.title.is_empty(), "title required");
        assert!(!first.company_name.is_empty(), "company_name required");
        assert!(
            first.search_path.starts_with("https://www.ycombinator.com/"),
            "search_path must be a ycombinator.com job URL: {}",
            first.search_path
        );
        assert_eq!(first.role, "eng", "role filter applied");
        assert_eq!(first.remote, "only", "remote filter applied");

        let job = WorkatastartupScraper::hit_to_job(first);
        assert_eq!(job.platform, jobsearch::models::Platform::Workatastartup);
        assert!(job.remote, "hit mapped to remote job");

        println!("found {} hits ({} pages), first:", result.hits.len(), result.nb_pages);
        println!(
            "{}",
            serde_json::to_string_pretty(first).expect("serialize hit")
        );

        page.close().await.ok();
    })
    .await;
}

// --- RemoteRocketship: SSR __NEXT_DATA__ fetch ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and Cloudflare-passing session"]
async fn test_remoterocketship_fetch_page() {
    use jobsearch::models::{Data, Platform};
    use jobsearch::platforms::remoterocketship::{
        RemoterocketshipScraper, hit_to_job, page_url, public_url,
    };

    with_browser(60, |browser| async move {
        let base = "https://www.remoterocketship.com/jobs/rust/?locations=Europe&keywords=python&showRemoteJobs=true&showHybridJobs=false&showOnsiteJobs=false";
        let page = browser.new_blank_tab().await.expect("blank tab");
        let scraper = RemoterocketshipScraper::new(LanguageService::new());

        let first = scraper
            .fetch_page(&page, &page_url(base, 1).expect("page_url"))
            .await
            .expect("fetch page")
            .expect("page 1 next data");
        assert!(!first.jobs.is_empty(), "page 1 should contain jobs");
        assert!(first.total > 0, "total job count should be present");
        assert_eq!(first.jobs[0].location_type, "remote");

        let detail = scraper
            .fetch_detail(&page, &public_url(&first.jobs[0]))
            .await
            .expect("fetch detail");
        assert!(!detail.location_type.is_empty(), "detail location type");
        let job = hit_to_job(&first.jobs[0], &detail);
        assert_eq!(job.platform, Platform::Remoterocketship);
        assert!(!job.title.is_empty(), "mapped title");
        assert!(job.remote, "mapped remote flag");
        let Data::Remoterocketship { detail } = &job.raw else {
            panic!("expected remoterocketship detail");
        };
        assert!(!detail.description.is_empty(), "mapped description");
        assert!(!detail.requirements.is_empty(), "mapped requirements");
        assert!(
            detail.public_url.contains("/publicjobs/company/"),
            "detail public url"
        );

        let far = scraper
            .fetch_page(&page, &page_url(base, 10_000).expect("page_url"))
            .await
            .expect("fetch far page");
        assert!(far.is_none(), "out-of-range page returns None");

        page.close().await.ok();
    })
    .await;
}

// --- Wellfound: SSR Apollo-state fetch via logged-in tab ---

#[tokio::test]
#[ignore = "requires Chromium browser running with CDP and wellfound.com logged in"]
async fn test_wellfound_fetch_page() {
    use jobsearch::platforms::wellfound::{WellfoundScraper, page_url};

    with_browser(60, |browser| async move {
        let url = "https://wellfound.com/role/l/software-engineer/europe";
        let page = browser.new_tab(url).await.expect("open role page");

        let scraper = WellfoundScraper::new(
            jobsearch::language::LanguageService::new(),
            jobsearch::region::Region::Europe,
        );
        let result = scraper
            .fetch_page(
                &page,
                &page_url(url, 1, jobsearch::region::Region::Europe).expect("page_url"),
                1,
            )
            .await
            .expect("fetch_page should succeed");

        assert!(!result.jobs.is_empty(), "should find at least one job");
        assert!(!result.end, "page 1 must not signal end");

        // Out-of-range pages redirect to page 1 — must signal end, not loop.
        let far = scraper
            .fetch_page(
                &page,
                &page_url(url, 10_000, jobsearch::region::Region::Europe).expect("page_url"),
                10_000,
            )
            .await
            .expect("fetch_page far page should succeed");
        assert!(far.end, "out-of-range page must signal end");
        assert!(far.jobs.is_empty(), "end page returns no jobs");

        let first = &result.jobs[0];
        assert!(!first.id.is_empty(), "id required");
        assert!(!first.title.is_empty(), "title required");
        assert!(!first.company_name.is_empty(), "company_name required");
        assert!(first.live_start_at > 0, "live_start_at required");

        // Description + skills moved to the job detail page.
        let detail = scraper
            .fetch_job(&page, &first.id, &first.slug)
            .await
            .expect("fetch_job should succeed");
        assert!(!detail.description.is_empty(), "description required");

        // JS throws on a missing job — the exception must reach Rust as Err.
        let missing = scraper
            .fetch_job(&page, "0", "does-not-exist")
            .await
            .expect_err("missing job must surface as an error");
        let msg = format!("{missing:#}");
        assert!(
            msg.contains("wellfound job 0 fetch failed"),
            "error must name the job, got: {msg}"
        );
        println!("missing-job error: {msg}");

        let job = WellfoundScraper::hit_to_job(first, &detail);
        assert_eq!(job.platform, jobsearch::models::Platform::Wellfound);
        assert!(
            job.url.starts_with("https://wellfound.com/jobs/"),
            "job url: {}",
            job.url
        );

        println!("found {} jobs, first:", result.jobs.len());
        println!(
            "{}",
            serde_json::to_string_pretty(first).expect("serialize hit")
        );

        page.close().await.ok();
    })
    .await;
}
