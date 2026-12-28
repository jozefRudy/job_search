use clap::{Args, Parser, Subcommand, ValueEnum};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Parser)]
#[command(name = "jobsearch", version = VERSION)]
#[command(about = "Unified job search CLI")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    Init,
    Update(UpdateCmd),
    List(ListCmd),
    Show(ShowCmd),
    Delete {
        ids: Vec<i64>,
    },
    React(ReactCmd),
    Set(SetCmd),
    Serve {
        #[arg(short, long, default_value = "8080")]
        port: u16,
    },
    Diagnose,
    Embed(EmbedCmd),
    Add(AddCmd),
}

fn non_empty_trimmed(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        Err("must not be blank".to_string())
    } else {
        Ok(trimmed.to_string())
    }
}

/// Add one job by hand as a Data::Other entry.
#[derive(Parser)]
pub struct AddCmd {
    #[arg(long)]
    pub platform: crate::models::Platform,
    #[arg(long)]
    pub external_id: String,
    #[arg(long)]
    pub title: String,
    /// Optional; must not be blank. Stored trimmed.
    #[arg(long, value_parser = non_empty_trimmed)]
    pub company: Option<String>,
    #[arg(long)]
    pub url: String,
    #[arg(long)]
    pub description: String,
    /// Post date/time in RFC 3339 format, e.g. 2026-10-06T14:00:00Z.
    #[arg(long)]
    pub posted_at: String,
    #[arg(long, action = clap::ArgAction::Set)]
    pub remote: bool,
}

#[derive(Parser)]
pub struct EmbedCmd {
    /// Number of jobs to embed in one batch.
    #[arg(long, default_value = "16")]
    pub batch_size: usize,

    /// Reset all vectorized flags and re-embed every job.
    #[arg(long)]
    pub force: bool,
}

#[derive(Parser)]
pub struct ListCmd {
    #[command(subcommand)]
    pub target: ListTarget,
}

#[derive(Subcommand)]
#[command(rename_all = "lower")]
pub enum ListTarget {
    All(AllListArgs),
    Upwork(UpworkListArgs),
    Nofluff(PlatformListArgs),
    Efinancialcareers(PlatformListArgs),
    Hackernews(PlatformListArgs),
    LinkedIn(PlatformListArgs),
    Reddit(PlatformListArgs),
    /// List Work at a Startup (YC) jobs
    Workatastartup(PlatformListArgs),
    /// List Wellfound jobs
    Wellfound(PlatformListArgs),
    /// List JustJoin.it jobs
    Justjoin(PlatformListArgs),
    /// List RemoteRocketship jobs
    Remoterocketship(PlatformListArgs),
    /// List Jobicy jobs
    Jobicy(PlatformListArgs),
    /// List Remote OK jobs
    Remoteok(PlatformListArgs),
    /// List Himalayas jobs
    Himalayas(PlatformListArgs),
}

#[derive(Args)]
pub struct AllListArgs {
    #[command(flatten)]
    pub common: CommonListArgs,

    /// Sort order: created, applied
    #[arg(long, value_enum, default_value = "created")]
    pub sort: CommonSortBy,
}

#[derive(Args)]
pub struct PlatformListArgs {
    #[command(flatten)]
    pub common: CommonListArgs,

    /// Sort order: created, applied
    #[arg(long, value_enum, default_value = "created")]
    pub sort: CommonSortBy,
}

#[derive(Args)]
pub struct ShowCmd {
    #[arg(required = true)]
    pub ids: Vec<i64>,
}

#[derive(Args)]
pub struct CommonListArgs {
    /// Filter by applied status: true/false. Omit for all.
    #[arg(long)]
    pub applied: Option<bool>,

    /// Filter by rating: liked, disliked, or neutral. Omit for all.
    #[arg(long)]
    pub rating: Option<crate::models::Rating>,

    /// Filter by remote status: true/false. Omit for all.
    #[arg(long)]
    pub remote: Option<bool>,

    /// Only include jobs created within the last N days.
    #[arg(long)]
    pub recency: Option<u32>,

    /// Search jobs by semantic query text.
    #[arg(long)]
    pub search: Option<String>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CommonSortBy {
    Created,
    Applied,
}

#[derive(Args)]
pub struct UpworkListArgs {
    #[command(flatten)]
    pub common: CommonListArgs,

    /// Sort order: created, `upwork_viewed`, applied
    #[arg(long, value_enum, default_value = "upwork_viewed")]
    pub sort: UpworkSortBy,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum UpworkSortBy {
    Created,
    #[value(name = "upwork_viewed")]
    UpworkViewed,
    Applied,
}

#[derive(Parser)]
pub struct SetCmd {
    #[command(subcommand)]
    pub field: SetField,
}

#[derive(Subcommand)]
pub enum SetField {
    /// Override the stored remote flag
    Remote {
        /// true or false
        #[arg(value_parser = clap::value_parser!(bool), value_name = "BOOL")]
        value: bool,
        #[arg(required = true)]
        ids: Vec<i64>,
    },

    /// Replace the application note (empty string clears it)
    // Optional positional before required `id` panics clap; use `"$(cat file)"` for multiline.
    Note {
        #[arg(value_name = "TEXT")]
        note: String,
        id: i64,
    },
}

#[derive(Parser)]
pub struct UpdateCmd {
    #[command(subcommand)]
    pub platform: UpdatePlatform,
}

#[derive(Parser)]
pub struct ReactCmd {
    #[command(subcommand)]
    pub action: ReactAction,
}

#[derive(Subcommand)]
pub enum ReactAction {
    /// Apply to a job (optional note)
    Apply {
        id: i64,
        /// Short single-line note
        #[arg(long, short, conflicts_with = "note_file")]
        note: Option<String>,
        /// Read note from file (for multiline cover letters)
        #[arg(long, short = 'f', conflicts_with = "note")]
        note_file: Option<std::path::PathBuf>,
    },

    /// Like one or more jobs
    Like { ids: Vec<i64> },

    /// Dislike one or more jobs
    Dislike { ids: Vec<i64> },

    /// Reset one or more jobs to neutral
    Neutral { ids: Vec<i64> },
}

#[derive(Subcommand)]
#[command(rename_all = "lower")]
pub enum UpdatePlatform {
    /// Fetch Upwork jobs
    Upwork,
    /// Fetch `NoFluffJobs` jobs
    Nofluff,
    /// Fetch eFinancialCareers jobs
    Efinancialcareers,
    /// Fetch Hacker News "Who is hiring?" jobs
    Hackernews,
    /// Fetch LinkedIn jobs
    LinkedIn,
    /// Fetch Reddit jobs
    Reddit,
    /// Fetch Work at a Startup (YC) jobs
    Workatastartup,
    /// Fetch Wellfound jobs
    Wellfound,
    /// Fetch JustJoin.it jobs
    Justjoin,
    /// Fetch RemoteRocketship jobs
    Remoterocketship,
    /// Fetch Jobicy jobs
    Jobicy,
    /// Fetch Remote OK jobs
    Remoteok,
    /// Fetch Himalayas jobs
    Himalayas,
    /// Fetch every ATS board listed by the data repo
    Ats,
}
