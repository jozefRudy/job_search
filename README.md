# jobsearch

Unified job search CLI that scrapes job boards, stores results in a local SQLite database, and lets you browse, rate, and semantically search postings via a terminal CLI or a web UI.

## Demo

![Demo](demo.gif)

Supported providers:

- [Upwork](https://www.upwork.com/nx/search/jobs/)
- [NoFluffJobs](https://nofluffjobs.com/)
- [eFinancialCareers](https://www.efinancialcareers.com/)
- [LinkedIn](https://www.linkedin.com/jobs/)
- [Hacker News](https://hn.algolia.com/?query=who%20is%20hiring) ("Who is hiring?" threads)
- [Reddit](https://www.reddit.com/r/rust/search/?q=who%27s%20hiring) (r/rust "Who's Hiring" thread)
- [Work at a Startup](https://www.workatastartup.com/jobs)
- [Wellfound](https://wellfound.com/jobs)
- [JustJoin.it](https://justjoin.it/)
- [RemoteRocketship](https://www.remoterocketship.com/)
- [Jobicy](https://jobicy.com/)
- [Remote OK](https://remoteok.com/)
- [Himalayas](https://himalayas.app/)
- ATS boards: [Greenhouse](https://www.greenhouse.com/), [Ashby](https://www.ashbyhq.com/), [Lever](https://www.lever.co/) - every company (board) in the [jobseek](https://github.com/colophon-group/jobseek) repo

## Installation

Download a prebuilt binary from [GitHub Releases](https://github.com/jozefRudy/job_search/releases). To build from source, see [Development](#development).

## How it works

All configuration lives in a single TOML file. `jobsearch init` writes a sample config to the standard config directory:

- **macOS**: `~/Library/Application Support/jobsearch/jobsearch.toml`
- **Linux**: `~/.config/jobsearch/jobsearch.toml`

The database (`jobsearch.db`, SQLite) and vector embeddings (Lance) live in the corresponding data directory (`~/Library/Application Support/jobsearch/` on macOS, `~/.local/share/jobsearch/` on Linux).

### Configuration by URL, not CLI args

Search customization is done **in the config file, not via command-line arguments** - by design. Each provider gets a list of `urls`; the URL parameters (keywords, salary filters, remote-only, date ranges, etc.) define what gets scraped. Want different results? Edit the URL in `jobsearch.toml`.

```toml
pause_ms = 2000

[personal_info]
location = "Europe"

[browser]
bin = "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"

[llm]
base_url = "https://api.deepseek.com"   # any OpenAI-compatible endpoint
model = "deepseek-flash"
api_key_env = "DEEPSEEK_API_KEY"        # name of the env var, never the key

[typesafe]                              # only for `jobsearch update ats`: remote region judge
base_url = "https://api.typesafe.ai"
model = "jev-latest"
api_key_env = "TYPESAFE_API_KEY"

[providers.nofluffjobs]
urls = ["https://nofluffjobs.com/remote?criteria=employment%3Db2b%20salary%3Eeur8000m%20jobLanguage%3Den&sort=newest"]

[providers.upwork]
urls = ["https://www.upwork.com/nx/search/jobs/?q=trading&sort=recency&per_page=50&t=0&hourly_rate=60-"]
```

The LLM section points at an OpenAI-compatible chat API, and only the Hacker News and Reddit scrapers use it - to pull structured fields (title, remote, salary, country) out of free-form "Who's Hiring" comments. The ATS ingest uses the separate `[typesafe]` judge instead: one call per unique set of posting locations, deciding whether a remote role allows your region. Every other provider is scraped from the DOM and makes no model call. The key is still validated up front, though: `jobsearch update` resolves `api_key_env` before dispatching to any provider, so a missing or blank key fails every `update` run, and the HN/Reddit paths add a cheap health-check call so a wrong key or model fails fast.

Scraping runs through a real Chromium-based browser (configured under `[browser]`), driven over CDP. Before running `update`, make sure the browser is running and that you're logged in where required (Upwork, LinkedIn, Work at a Startup). Commands attach to the running browser session.

## Workflow

```bash
# 1. One-time setup: create sample config, launch browser, open provider tabs
#    (edit the config first if your browser binary path differs)
jobsearch init

# 2. Fetch fresh postings from a provider (run for each provider you use)
jobsearch update nofluff
jobsearch update upwork
jobsearch update efinancialcareers
jobsearch update hackernews
jobsearch update linkedin
jobsearch update reddit
jobsearch update workatastartup
jobsearch update wellfound
jobsearch update justjoin
jobsearch update remoterocketship
jobsearch update jobicy
jobsearch update remoteok
jobsearch update himalayas
jobsearch update ats # greenhouse, ashby, lever
```

```bash
# 3. Embed new postings for semantic/vector search
jobsearch embed            # incremental; --force to re-embed everything

# 4. Rate postings (liked/disliked) from your agent session:
#    jobsearch list all --rating neutral --recency 7
#    jobsearch react like <id>   /   jobsearch react dislike <id>

# 5. Browse and search everything in the web UI (default port 8080)
jobsearch serve            # or: jobsearch serve --port 3000
```

Open `http://localhost:8080` - the UI shows all jobs in one unified view with sorting, filtering, and vector search. The backend embeds the compiled SolidJS frontend, so no separate frontend process is needed.

### Screenshots

Job list:

![Job list](docs/list.png)

Job detail:

![Job detail](docs/detail.png)

Embeddings use `nomic-ai/nomic-embed-text-v1.5` via fastembed (runs locally, no API key needed). Vectors are stored in Lance; only jobs not yet vectorized are embedded on each run.

Check what's taking up space (SQLite size, downloaded models, Lance datasets, total jobs):

```bash
jobsearch diagnose
```

## Development

A Nix devenv shell is provided (`devenv.nix`) with all dependencies, including `cargo sqlx prepare` for offline SQLx builds (`.sqlx/` is committed).

```bash
cargo build && cargo clippy --all-targets && cargo test && cargo fmt
```

Frontend (for development): SolidJS + TanStack Query, API types generated from the backend's OpenAPI spec via orval.

```bash
cd frontend && pnpm install && pnpm typecheck && pnpm test run && pnpm build
```

## License

MIT
