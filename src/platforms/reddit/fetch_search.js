// Verified facts:
// - search.json now 403s for logged-in sessions (anti-bot HTML block page);
//   same for new.json/hot.json/sticky.json. The HTML search page still
//   server-renders results, so thread discovery parses it in-page.
// - the HTML page honours sort=new, so the first title match is the latest
//   thread (search.json ignored q entirely for sort=new)
// - login guard duplicated from fetch.js on purpose: keep both in sync
(async function() {
  // login check via /api/me.json — document.cookie is useless here
  // (reddit_session/token_v2 are HttpOnly). Anonymous response has no data.name.
  const me = await (await fetch('/api/me.json', { credentials: 'include' })).json();
  if (!me?.data?.name) {
    throw new Error('Reddit login required. Open reddit.com in Brave and log in.');
  }
  const req = __REDDIT_REQUEST__;
  const res = await fetch(req.url, { credentials: 'include' });
  // do NOT throw on !res.ok — return { status } so Rust can backoff on 429
  if (!res.ok) return { status: res.status, posts: [] };
  const doc = new DOMParser().parseFromString(await res.text(), 'text/html');
  const posts = [...doc.querySelectorAll('a[data-testid="post-title"]')].flatMap((a) => {
    const id = a.getAttribute('href')?.match(/^\/r\/[^/]+\/comments\/([a-z0-9]+)\//)?.[1];
    const title = a.getAttribute('aria-label');
    return id && title ? [{ id, title }] : [];
  });
  return { status: res.status, posts };
})()
