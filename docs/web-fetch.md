# Web fetch architecture

`web_fetch` keeps its URL-array and character-pagination interface. It now uses
a document pipeline rather than treating every successful response as an HTML
article. No hosted reader, proxy subscription or Python service is required.

## Request flow

1. Try bounded HTTP first. Validate and pin public DNS results on every hop.
   Public cross-host redirects are allowed; private targets, URL credentials,
   non-HTTP schemes and oversized bodies remain blocked.
2. Preserve Markdown, text, JSON and XML without interpreting embedded HTML.
   For HTML, prefer semantic document containers, then article extraction on
   a clone, then a cleaned body. Output keeps headings, code, links and tables.
3. Retry transient HTTP failures at most once. Honor `Retry-After` within the
   total deadline. Serialize document attempts for the same hostname, leaving
   unrelated sites independent.
4. Escalate empty documents, explicit challenge responses and HTTP 403 to the
   render stage. Do not escalate security failures, HTTP 401, 404, rate limits
   or ordinary upstream server failures. Coy has no browser engine yet
   ([ADR 0002](adr/0002-browser-engine-in-a-daemon-owned-process.md)): the
   render stage answers at once, and the fetch fails with the HTTP stage's
   error and code, noting that no browser rendering was tried.
5. Both HTTP and browser paths recognize the documented `cf-mitigated:
   challenge` response header, even with HTTP 200. Page titles, prose and text
   length are not used to guess authentication or challenge status.

Each document has one overall deadline covering queueing, retries and rendering.
The HTTP stage uses a fraction of the remaining budget to leave room for rendering.
Results carry the final `url`, `requestedUrl`, format, attempted stages and
failure details. The final tool text includes error codes and failed stages.
Pagination and final formatting preserve source whitespace, including empty
and whitespace-only slices.

## Browser and privacy

This section describes the render stage over a browser that speaks the DevTools
protocol, which the core no longer searches for or starts; it applies again
once a browser engine is configured. The browser reuses a process but gets an
isolated context per document. The HTTP
path uses an ephemeral, domain-scoped cookie jar for redirects and meta refresh.
Neither path imports the user's signed-in profile or shares cookies between
calls. Paused browser requests receive a single pinned response; the browser owns
redirect URLs, method changes and cookie updates, with every next hop gated.

The public-IP transport remains the core's own HTTP client even for the browser. This retains
DNS-rebinding protection, but does **not** reproduce native browser TLS
fingerprints. CAPTCHA, authenticated content and IP blocks are not guaranteed
to work. A nonempty HTTP 200 page without explicit challenge headers may still
be a login or challenge page; the runtime does not claim semantic verification.
Explicit HTTP or challenge failures are not cached as successful page reads.

## Dependencies and reference boundary

Crawlee's documented session, concurrency and blocking concepts were
studied; its implementation code was not copied, translated or adapted into
these modules.

## Focused checks

```powershell
cargo test --manifest-path native/core/Cargo.toml -p mixdog-tools --features policy-observer,test-support web
```

The render stage's checks drive a scripted DevTools server and deterministic HTTP
fixtures (redirects, cookies and request interception); no browser is installed
or started.
