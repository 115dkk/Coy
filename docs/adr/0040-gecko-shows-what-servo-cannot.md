---
status: accepted (2026-12-26)
---

# Gecko shows what Servo cannot

Servo shows most sites and cannot play a video, has no passkeys, and is turned away by some sites (ADR 0002). Until now the rest goes to the person's own browser. The owner has approved a second engine: "서보에서 제대로 동작하지 않는 놈은 겍코에 던져야 하기 때문입니다.", with the name "Gecko engine" and never "Firefox".

A trial has settled what was open: Mozilla's build of Gecko, unchanged, does all that a tab needs when a few scripts of Coy's take the place of Firefox's own. It paints without a window and hands the picture over, says when it has painted and is quiet when nothing changes, takes the syllables of an input method, and plays H.264.

## Decisions

1. **Gecko as Mozilla builds it, and no build of our own.** Coy starts the long-term version (ESR) with an application of its own (`-app`), whose scripts do what Firefox's would. A new ESR comes out every two weeks. A build of our own would mean merging, building for two systems and testing 26 times a year, and the trial has found nothing that needs one.
2. **It comes from Mozilla's server when it is first wanted**, about 85 MB. Coy's archives do not grow, and Coy passes nothing on that is Mozilla's. Each version of Coy knows one version of Gecko by its checksum. The person is asked before the download, once.
3. **`coy-gecko` is an engine program like `coy-engine`.** It stands behind the same seam (`Engine` and `Page` of `coy-engine-host`), so the core and the desktop speak to it as they do now. It starts Gecko and speaks with its scripts over a connection on this computer that only this Gecko can open. No page of the web runs in this program itself.
4. **It is a third kind of engine**, beside the two of ADR 0030, with a profile, a host id, a token and a count of failed starts of its own. Whoever is signed in somewhere in Servo signs in once more.
5. **The person decides, and Coy remembers it for the site.** A button in the bar of a tab opens the page with the other engine. A site that is known to lack only video in Servo opens with Gecko from the start, where it is there. A page that is with Gecko stays with it when it goes to another site by itself: somebody who signs in by way of another site would come back as a stranger.
6. **Gecko connects to nothing but `coy-gecko`.** All that a page asks for goes through a proxy there, which looks up the names and asks `coy-engine-reach`
   about every address before it connects. That is the rule of ADR 0030, decision 3, at the same point: where the connection is made. Gecko looks up no
   name itself. HTTP/3 and WebRTC, which would go beside a proxy, are off. On Windows and on Linux with Landlock before version 4, the fence does not limit
   connections, so the proxy is a setting of Gecko's and not a wall.
7. **There are two fences, Gecko's and Coy's.** With Servo a page runs in the engine's own process, so ADR 0029 takes from that everything. Gecko runs pages in processes of their own, which it shuts in itself. Coy's fence is around all of Gecko, for the case that a page gets through the first one, and it is lower than Servo's:
   - _Linux:_ Landlock and the filter as before, and on top of them: only programs in Gecko's own folder can be started, no TCP connection but to the proxy
     port where Landlock can limit it, and no sockets with names. It has to let through the call by which Gecko sets up its own filter, and `/proc`, which
     has the command lines of the person's other programs in it. A process may make a new user namespace because Gecko's own sandbox does so.
   - _Windows:_ the low level, a token whose list has only the person, the session and what everybody may, a job, and a desktop of its own. **It reads what
     the person may read.** Without the person's name in the token Gecko does not start: its processes find each other over pipes that are open to whoever
     has made them, by name. It can change the person's folders at the low level, such as `AppData\LocalLow`.
   - So on Windows Coy's own folder is closed for reading to everything at the low level. The keys and the conversations are in there.
8. **What the web asks for and does not get stays as it is** (ADR 0030, decision 6), but for video and sound. On Linux there is no sound yet: the sound
   server is reached over a socket with a name. No content protection (Widevine): sites that need it open in the person's browser.
9. **Coy says what it is.** In Settings, About, beside the licence: the engine is Gecko, made by Mozilla. That is all it says of the two (the owner's words of 2026-12-26: no sentence tells what Coy has nothing to do with).
10. **A workflow looks for a new ESR every day** and fails when there is one (`dependency-audit.yml`). A script writes its version and checksums
    (`scripts/gecko.mjs`), and the pull request with them tries it on both systems. It does not open that pull request by itself: one that a workflow
    has opened with GitHub's own token starts no checks.

## Found on the way

- **On Windows Gecko needs two empty folders** (2026-12-26). It makes `Coy\Gecko engine` below both kinds of the person's application data before anything else. Behind the fence it may not, and then it neither ends nor opens a window. The self test did not notice, because the tests of the scripts had run on the same computer before, without the fence. Now `coy-gecko` makes both, the setup takes them away, and the self test goes first.
- **Gecko may not look into the folders above its own there,** since Coy's data are closed to it. It asks for their names a few times, is refused, and starts all the same.
- **A link that a page may not follow does not cost the page.** Gecko sometimes took the proxy's empty answer for a fault of the page, and the page gave way to an empty one. The scripts keep the page now.

## Considered

- _A build of our own with a patch for the pipes._ It would let Gecko behind the whole fence of ADR 0029 on Windows. It costs the upkeep of decision 1. If what decision 7 leaves open turns out to be too much, this is the way, and the scripts stay as they are.
- _The person's own Firefox over WebDriver BiDi,_ as ADR 0002 had it. Pages can see that they are driven (`navigator.webdriver`), it has no running composition for an input method, and it takes a Firefox that is there.
- _Playwright's Firefox._ It gives 25 pictures a second as JPEG, and is behind Mozilla's by a version.
- _To pass Gecko on in Coy's archives._ They would grow by a half for everybody, and whatever of Mozilla's names and pictures is in it would have to go first.

## Later

Passkeys. Gecko offers them, but the system's dialog needs a window to belong to, and Coy's is in another process.

## Not known yet

- Sound on Windows: the clip of the trial was muted.
- How much memory a day with many tabs takes. One page took about 470 MB in Gecko's first process on Windows, and 40 in its own.
- Whether `/proc` can stay closed on Linux. Gecko and the C library read of it only what is a process's own.
