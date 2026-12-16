CREATE INDEX IF NOT EXISTS idx_jobs_created_filter_cover
ON jobs(created_at DESC, rating, platform, remote);
