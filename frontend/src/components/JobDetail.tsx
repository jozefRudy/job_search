import { useNavigate, useParams } from "@solidjs/router";
import { createSignal, For, type JSX, Show } from "solid-js";
import { match } from "ts-pattern";
import {
  type Job,
  type Rating,
  useApplyJob,
  useDeleteJob,
  useGetJob,
  useRateJob,
} from "~/api";
import { Button } from "~/components/ui/Button";
import { Card } from "~/components/ui/Card";
import { ErrorAlert } from "~/components/ui/ErrorAlert";
import { Icon } from "~/components/ui/Icon";
import { Container } from "~/components/ui/layout/Container";
import { Grid } from "~/components/ui/layout/Grid";
import { Row } from "~/components/ui/layout/Row";
import { Stack } from "~/components/ui/layout/Stack";
import { Markdown } from "~/components/ui/Markdown";
import { ConfirmModal } from "~/components/ui/Modal";
import { Skeleton } from "~/components/ui/Skeleton";
import { Swap } from "~/components/ui/Swap";
import { cn, fmtRelative, ratingEmoji } from "~/lib/utils";

export function JobDetail() {
  const params = useParams();
  const navigate = useNavigate();
  const id = () => Number(params.id);

  const jobQuery = useGetJob(id);

  return (
    <Container maxWidth="md" paddingX="sm" class="py-6">
      <Stack gap="md">
        <Button
          variant="link"
          size="sm"
          class="self-start"
          onClick={() => navigate(-1)}
        >
          ← Back
        </Button>

        <Show when={jobQuery.error} keyed>
          {(err) => <ErrorAlert>Error loading job: {err.message}</ErrorAlert>}
        </Show>
        <Show when={!jobQuery.error}>
          <Show when={jobQuery.data} keyed fallback={<Skeleton class="h-96" />}>
            {(j) => <JobDetailContent job={j} />}
          </Show>
        </Show>
      </Stack>
    </Container>
  );
}

export function JobDetailContent(props: { job: Job }) {
  const j = props.job;
  const rateMutation = useRateJob();
  const applyMutation = useApplyJob();
  const deleteMutation = useDeleteJob();
  const [showDelete, setShowDelete] = createSignal(false);

  function handleRate(rating: Rating) {
    rateMutation.mutate({ id: j.id, data: { rating } });
  }

  function handleApply(applied: boolean) {
    applyMutation.mutate({ id: j.id, data: { applied } });
  }

  function handleDelete() {
    deleteMutation.mutate({ id: j.id });
  }

  const mutationError = () =>
    applyMutation.error?.message ??
    deleteMutation.error?.message ??
    rateMutation.error?.message;

  return (
    <Stack gap="md">
      <Show when={mutationError()}>
        {(msg) => <ErrorAlert>Error updating job: {msg()}</ErrorAlert>}
      </Show>

      <div class="card bg-base-200">
        <div class="card-body">
          <h2 class="card-title text-xl">
            #{j.id} [{j.platform}] {j.title}
          </h2>
          <p class="text-base-content/70">
            {fmtRelative(j.created_at)} | {j.budget ?? "no budget available"}
          </p>
          <p>
            <a
              href={j.url}
              target="_blank"
              class="link link-primary"
              rel="noopener"
            >
              {j.url}
            </a>
          </p>
          <Row gap="sm" class="flex-wrap">
            <For each={j.tags}>
              {(tag) => <span class="badge badge-sm">{tag}</span>}
            </For>
          </Row>
          <Row gap="sm" class="flex-wrap">
            <span
              class={cn(
                "badge badge-sm",
                j.remote ? "badge-success" : "badge-neutral",
              )}
            >
              {j.remote ? "remote" : "not remote"}
            </span>
          </Row>
        </div>
      </div>

      <Card>
        <Card.Body>
          <Card.Title class="text-lg">Actions</Card.Title>
          <Row gap="sm" align="center">
            <Button
              variant={j.rating === "liked" ? "primary" : "ghost"}
              size="sm"
              onClick={() => handleRate("liked")}
            >
              {ratingEmoji("liked")} Like
            </Button>
            <Button
              variant={j.rating === "disliked" ? "danger" : "ghost"}
              size="sm"
              onClick={() => handleRate("disliked")}
            >
              {ratingEmoji("disliked")} Dislike
            </Button>
            <Button
              variant={j.rating === "neutral" ? "secondary" : "ghost"}
              size="sm"
              onClick={() => handleRate("neutral")}
            >
              {ratingEmoji("neutral")} Neutral
            </Button>
            <div class="divider divider-horizontal mx-1" />
            <Swap
              checked={!!j.applied_at}
              onChange={(applied) => handleApply(applied)}
              size="sm"
              on={
                <Row gap="sm" align="center">
                  <Icon
                    id="cancel_schedule_send"
                    class="size-[1em] text-error"
                  />
                  <span class="text-xs">Un-apply</span>
                </Row>
              }
              off={
                <Row gap="sm" align="center">
                  <Icon id="send" class="size-[1em] text-primary" />
                  <span class="text-xs">Apply</span>
                </Row>
              }
            />
          </Row>
          <div>
            <Button
              variant="danger"
              size="sm"
              onClick={() => setShowDelete(true)}
            >
              🗑️ Delete
            </Button>
          </div>
        </Card.Body>
      </Card>

      <Show when={j.platform === "upwork"}>
        <UpworkDetail job={j} />
      </Show>
      <Show when={j.platform === "nofluffjobs"}>
        <NoFluffDetail job={j} />
      </Show>
      <Show when={j.platform === "efinancialcareers"}>
        <EfinancialcareersDetail job={j} />
      </Show>
      <Show when={j.platform === "hackernews"}>
        <HackerNewsDetail job={j} />
      </Show>
      <Show when={j.platform === "linkedin"}>
        <LinkedInDetail job={j} />
      </Show>
      <Show when={j.platform === "reddit"}>
        <RedditDetail job={j} />
      </Show>
      <Show when={j.platform === "workatastartup"}>
        <WorkatastartupDetail job={j} />
      </Show>
      <Show when={j.platform === "wellfound"}>
        <WellfoundDetail job={j} />
      </Show>
      <Show when={j.platform === "justjoin"}>
        <JustjoinDetail job={j} />
      </Show>
      <Show when={j.platform === "remoterocketship"}>
        <RemoterocketshipDetail job={j} />
      </Show>
      <Show when={j.platform === "jobicy"}>
        <JobicyDetail job={j} />
      </Show>
      <Show when={j.platform === "remoteok"}>
        <RemoteokDetail job={j} />
      </Show>
      <Show when={j.platform === "himalayas"}>
        <HimalayasDetail job={j} />
      </Show>
      <Show when={isAts(j.raw)}>
        <AtsDetail job={j} />
      </Show>
      <Show when={j.raw.platform === "other"}>
        <OtherDetail job={j} />
      </Show>

      <ApplicationCard appliedAt={j.applied_at} note={j.note} />

      <ConfirmModal
        open={showDelete()}
        onClose={() => setShowDelete(false)}
        onConfirm={() => {
          setShowDelete(false);
          handleDelete();
        }}
        title="Delete job?"
        message={`Delete "${props.job.title}"? This cannot be undone.`}
        confirmText="Delete"
        confirmVariant="danger"
      />
    </Stack>
  );
}

type AtsData = Extract<
  Job["raw"],
  { platform: "greenhouse" | "ashby" | "lever" }
>;

const isAts = (raw: Job["raw"]): raw is AtsData =>
  raw.platform === "greenhouse" ||
  raw.platform === "ashby" ||
  raw.platform === "lever";

export function AtsDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (!isAts(raw)) return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow label="Company" value={d.company} />
            <DetailRow label="Locations" value={d.location_names.join(", ")} />
          </DetailList>
          <Show when={d.description} keyed>
            {(text) => <MarkdownDescription label="Description" text={text} />}
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function OtherDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "other") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <Show when={d.company}>
              <DetailRow label="Company" value={d.company ?? ""} />
            </Show>
            <DetailRow
              label="Posted"
              value={fmtRelative(props.job.created_at)}
            />
          </DetailList>
          <Show when={d.description}>
            <MarkdownDescription label="Description" text={d.description} />
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function UpworkDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "upwork") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow label="Exact budget" value={d.exact_budget} />
            <DetailRow label="Experience" value={d.experience_level} />
            <DetailRow label="Project type" value={d.project_type} />
            <DetailRow label="Duration" value={d.duration} />
            <DetailRow label="Hours/week" value={d.hours_per_week} />
            <DetailRow label="Hires" value={d.hires} />
            <DetailRow label="Proposals" value={d.proposals} />
            <DetailRow
              label="Last viewed"
              value={d.last_viewed ? fmtRelative(d.last_viewed) : "never"}
            />
            <DetailRow label="Interviewing" value={d.interviewing} />
            <DetailRow label="Invites sent" value={d.invites_sent} />
            <DetailRow label="Unanswered" value={d.unanswered_invites} />
          </DetailList>
          <Show when={d.description}>
            <MarkdownDescription label="Description" text={d.description} />
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function NoFluffDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "nofluffjobs") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow label="Company" value={d.company} />
            <DetailRow label="Seniority" value={d.seniority} />
            <Show when={d.locations && d.locations.length > 0}>
              <DetailRow
                label="Locations"
                value={d.locations?.join(", ") ?? ""}
              />
            </Show>
            <DetailRow label="Valid until" value={d.offer_valid_until} />
            <Show when={d.must_have && d.must_have.length > 0}>
              <DetailRow
                label="Must have"
                value={d.must_have?.join(", ") ?? ""}
              />
            </Show>
            <Show when={d.languages && d.languages.length > 0}>
              <DetailRow
                label="Languages"
                value={d.languages?.join(", ") ?? ""}
              />
            </Show>
          </DetailList>
          <Show when={d.requirements}>
            <MarkdownDescription label="Requirements" text={d.requirements} />
          </Show>
          <Show when={d.nice_to_have}>
            <MarkdownDescription label="Nice to have" text={d.nice_to_have} />
          </Show>
          <Show when={d.description}>
            <MarkdownDescription label="Description" text={d.description} />
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function HackerNewsDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "hackernews") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow
              label="Author"
              value={
                <a
                  class="link link-primary"
                  href={d.author_threads_url}
                  target="_blank"
                  rel="noreferrer"
                >
                  {d.author}
                </a>
              }
            />
            <DetailRow label="Company" value={d.company ?? props.job.company} />
            <DetailRow label="Role" value={d.role} />
            <DetailRow label="Location" value={d.location} />
          </DetailList>
          <Show when={d.description} keyed>
            {(text) => <MarkdownDescription label="Description" text={text} />}
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function RedditDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "reddit") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow label="Subreddit" value={`r/${d.subreddit}`} />
            <DetailRow
              label="Author"
              value={
                <a
                  class="link link-primary"
                  href={`https://www.reddit.com${d.permalink}`}
                  target="_blank"
                  rel="noreferrer"
                >
                  {d.author}
                </a>
              }
            />
            <DetailRow label="Company" value={d.company ?? props.job.company} />
            <DetailRow label="Role" value={d.role} />
            <DetailRow label="Location" value={d.location} />
            <DetailRow label="Posted" value={fmtRelative(d.posted_at)} />
          </DetailList>
          <Show when={d.description} keyed>
            {(text) => <MarkdownDescription label="Description" text={text} />}
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function WorkatastartupDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "workatastartup") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow label="Company" value={d.company_name} />
            <DetailRow
              label="Website"
              value={
                d.company_website ? (
                  <a
                    class="link link-primary"
                    href={d.company_website}
                    target="_blank"
                    rel="noreferrer"
                  >
                    {d.company_website}
                  </a>
                ) : undefined
              }
            />
            <DetailRow label="Sector" value={d.company_parent_sector} />
            <DetailRow label="Team size" value={d.company_team_size} />
            <DetailRow label="Stage" value={d.company_waas_stage} />
            <DetailRow label="Job type" value={d.job_type} />
            <DetailRow label="Remote" value={d.remote} />
            <DetailRow label="Eng type" value={d.eng_type.join(", ")} />
            <DetailRow
              label="Min experience"
              value={match(d.min_experience)
                .with(null, undefined, () => undefined)
                .with(0, () => "Any (new grads OK)")
                .otherwise((yrs) => `${yrs}+ yrs`)}
            />
            <DetailRow label="Skills" value={d.skills.join(", ")} />
            <DetailRow label="US visa" value={d.us_visa_required} />
            <DetailRow
              label="Salary range"
              value={d.has_salary ? "listed" : "not listed"}
            />
            <DetailRow
              label="Equity range"
              value={d.has_equity ? "listed" : "not listed"}
            />
            <DetailRow
              label="Interview process"
              value={d.has_interview_process ? "described" : "not described"}
            />
          </DetailList>
          <Show when={d.company_description} keyed>
            {(text) => <DetailRow label="About company" value={text} />}
          </Show>
          <Show when={d.description} keyed>
            {(text) => <MarkdownDescription label="Description" text={text} />}
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function JustjoinDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "justjoin") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow label="Company" value={d.company} />
            <DetailRow label="City" value={d.city} />
            <DetailRow label="Locations" value={d.locations.join(", ")} />
            <DetailRow label="Workplace" value={d.workplace_type} />
            <DetailRow label="Experience level" value={d.experience_level} />
            <DetailRow label="Salary" value={d.salary} />
            <DetailRow label="Languages" value={d.languages.join(", ")} />
            <DetailRow
              label="Required skills"
              value={d.required_skills.map((s) => s.name).join(", ")}
            />
            <DetailRow
              label="Nice to have"
              value={d.nice_to_have_skills.map((s) => s.name).join(", ")}
            />
            <DetailRow label="Apply method" value={d.apply_method} />
            <DetailRow
              label="Apply URL"
              value={
                d.apply_url ? (
                  <a
                    class="link link-primary break-all"
                    href={d.apply_url}
                    target="_blank"
                    rel="noreferrer"
                  >
                    {d.apply_url}
                  </a>
                ) : undefined
              }
            />
            <DetailRow label="Posted" value={fmtRelative(d.posted_at)} />
          </DetailList>
          <Show when={d.description} keyed>
            {(text) => <MarkdownDescription label="Description" text={text} />}
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function JobicyDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "jobicy") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow label="Company" value={d.company} />
            <DetailRow label="Industry" value={d.industry.join(", ")} />
            <DetailRow label="Job type" value={d.job_type.join(", ")} />
            <DetailRow label="Level" value={d.level} />
            <DetailRow label="Location" value={d.geo} />
            <DetailRow label="Posted" value={fmtRelative(d.posted_at)} />
            <DetailRow
              label="Expires"
              value={d.expiry_date ? fmtRelative(d.expiry_date) : undefined}
            />
          </DetailList>
          <Show when={d.excerpt} keyed>
            {(text) => <DetailRow label="Excerpt" value={text} />}
          </Show>
          <Show when={d.description} keyed>
            {(text) => <MarkdownDescription label="Description" text={text} />}
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function RemoteokDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "remoteok") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow label="Company" value={d.company} />
            <DetailRow label="Location" value={d.location} />
            <DetailRow label="Salary" value={d.salary} />
            <DetailRow
              label="Source"
              value={
                <a
                  class="link link-primary"
                  href="https://remoteok.com/"
                  target="_blank"
                  rel="noreferrer"
                >
                  Remote OK
                </a>
              }
            />
            <DetailRow label="Posted" value={fmtRelative(d.posted_at)} />
          </DetailList>
          <Show when={d.description} keyed>
            {(text) => <MarkdownDescription label="Description" text={text} />}
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function HimalayasDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "himalayas") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow label="Company" value={d.company} />
            <DetailRow
              label="Location restrictions"
              value={d.location_restrictions.join(", ")}
            />
            <DetailRow label="Job type" value={d.employment_type.join(", ")} />
            <DetailRow
              label="Experience"
              value={
                d.experience_months != null
                  ? `${Math.round(d.experience_months / 12)}+ yrs`
                  : undefined
              }
            />
            <DetailRow label="Salary" value={d.salary} />
            <DetailRow label="Categories" value={d.categories.join(", ")} />
            <DetailRow label="Posted" value={fmtRelative(d.posted_at)} />
            <DetailRow
              label="Expires"
              value={d.expiry_date ? fmtRelative(d.expiry_date) : undefined}
            />
          </DetailList>
          <Show when={d.description} keyed>
            {(text) => <MarkdownDescription label="Description" text={text} />}
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function RemoterocketshipDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "remoterocketship") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow label="Company" value={d.company} />
            <DetailRow label="Location" value={d.location} />
            <DetailRow
              label="Location countries"
              value={d.location_countries.join(", ")}
            />
            <DetailRow label="Location type" value={d.location_type} />
            <DetailRow label="Employment type" value={d.employment_type} />
            <DetailRow label="Salary" value={d.salary} />
            <DetailRow label="Tech stack" value={d.tech_stack.join(", ")} />
            <DetailRow
              label="Job page"
              value={
                d.public_url ? (
                  <a
                    class="link link-primary break-all"
                    href={d.public_url}
                    target="_blank"
                    rel="noreferrer"
                  >
                    {d.public_url}
                  </a>
                ) : undefined
              }
            />
            <DetailRow label="Posted" value={fmtRelative(d.posted_at)} />
          </DetailList>
          <Show when={d.company_description} keyed>
            {(text) => (
              <MarkdownDescription label="Company description" text={text} />
            )}
          </Show>
          <Show when={d.description} keyed>
            {(text) => <MarkdownDescription label="Description" text={text} />}
          </Show>
          <Show when={d.requirements} keyed>
            {(text) => <MarkdownDescription label="Requirements" text={text} />}
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function WellfoundDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "wellfound") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow
              label="Company"
              value={
                <span class="inline-flex items-center gap-2">
                  <Show when={d.company_logo_url} keyed>
                    {(url) => (
                      <img
                        src={url}
                        alt={`${d.company_name} logo`}
                        class="h-5 w-5 rounded object-contain"
                      />
                    )}
                  </Show>
                  {d.company_name}
                </span>
              }
            />
            <DetailRow label="About company" value={d.company_high_concept} />
            <DetailRow
              label="Company size"
              value={d.company_size?.replace("SIZE_", "").replaceAll("_", "-")}
            />
            <DetailRow label="Compensation" value={d.compensation} />
            <DetailRow label="Job type" value={d.job_type} />
            <DetailRow label="Locations" value={d.location_names.join(", ")} />
            <DetailRow label="Remote" value={d.remote ? "yes" : "no"} />
            <DetailRow label="Remote kind" value={d.remote_kind} />
            <DetailRow
              label="Remote accepted"
              value={d.accepted_remote_location_names.join(", ")}
            />
            <DetailRow
              label="Experience"
              value={match([d.years_experience_min, d.years_experience_max])
                .with([null, null], [undefined, null], () => undefined)
                .otherwise(
                  ([min, max]) =>
                    `${min ?? 0}+${max != null ? `–${max}` : ""} yrs`,
                )}
            />
            <DetailRow label="Role" value={d.primary_role_title} />
            <DetailRow label="Posted" value={fmtRelative(d.posted_at)} />
          </DetailList>
          <Show when={d.description} keyed>
            {(text) => <MarkdownDescription label="Description" text={text} />}
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function EfinancialcareersDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "efinancialcareers") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow label="Company" value={d.company} />
            <DetailRow label="Location" value={d.location} />
            <DetailRow label="Employment type" value={d.employment_type} />
            <DetailRow label="Posted" value={fmtRelative(d.posted_at)} />
          </DetailList>
          <Show when={d.description}>
            <MarkdownDescription label="Description" text={d.description} />
          </Show>
        </Stack>
      </div>
    </div>
  );
}

export function LinkedInDetail(props: { job: Job }) {
  const raw = props.job.raw;
  if (raw.platform !== "linkedin") return null;
  const d = raw.detail;
  return (
    <div class="card bg-base-200">
      <div class="card-body">
        <h3 class="card-title text-lg">Details</h3>
        <Stack gap="sm">
          <DetailList>
            <DetailRow label="Company" value={d.company} />
            <DetailRow label="Location" value={d.location} />
            <DetailRow label="Workplace type" value={d.workplace_type} />
            <DetailRow label="Employment type" value={d.employment_type} />
            <DetailRow label="Industries" value={d.industries} />
            <DetailRow label="Salary" value={d.salary} />
          </DetailList>
          <Show when={d.description}>
            <MarkdownDescription label="Description" text={d.description} />
          </Show>
        </Stack>
      </div>
    </div>
  );
}

function MarkdownDescription(props: { label: string; text: string }) {
  return (
    <div>
      <span class="font-semibold">{props.label}:</span>
      <Markdown class="mt-1" text={props.text} />
    </div>
  );
}

function ApplicationCard(props: {
  appliedAt?: string | null;
  note?: string | null;
}) {
  return (
    <Card>
      <Card.Body>
        <Card.Title class="text-lg">Job Application</Card.Title>
        <Show
          when={props.appliedAt}
          fallback={<p class="text-base-content/70">Not applied yet.</p>}
        >
          {(d) => <p class="text-success">Applied {fmtRelative(d())}</p>}
        </Show>
        <Show when={props.note}>
          {(n) => <Markdown class="text-base-content/70" text={n()} />}
        </Show>
      </Card.Body>
    </Card>
  );
}

function DetailList(props: { children: JSX.Element }) {
  return (
    <Grid cols={2} gap="sm" class="grid-cols-[max-content_1fr]">
      {props.children}
    </Grid>
  );
}

function DetailRow(props: {
  label: string;
  value: JSX.Element | null | undefined;
}) {
  if (!props.value) return null;
  return (
    <>
      <span class="font-semibold text-base-content/70">{props.label}</span>
      <span>{props.value}</span>
    </>
  );
}
