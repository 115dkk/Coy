---
status: accepted (2026-12-29)
---

# A person takes the sign-in of one site over from their own Firefox

Coy's engines are signed in nowhere. ADR 0055 lets a person sign in once for the agents, and left room for sign-ins from Firefox. ADR 0056 lends a tab of the person's own browser, which has to run for that. Somebody who uses Firefox every day wants a site to be there in Coy as well, without typing the password again.

Firefox keeps its cookies in a file that is open to the person's own account. No protection has to be got round for it.

## Decisions

1. **The person names the site, and only that one is asked for.** They type `github.com` or paste an address, and Firefox's file is searched for that registrable domain and what is below it. A suffix that many share (`co.kr`, `github.io`), an IP address and a computer of this house are refused.
2. **Coy offers no list of sites.** Such a list would be what the person visits, and that is their history. It is never made, not even on the screen of this computer. What can be seen is what they have taken over.
3. **They choose whose tabs get it**, the agents' or their own, each time. The agents' is the default of the screen. With it every agent on this computer can act at that site as the person, until they take it away. ADR 0055 (decision 8) still asks before something is sent.
4. **Only the desktop on this computer can ask for it.** No tool of an agent, no phone, no window of another computer and no program beside the desktop. The method table says so, and the service looks a second time.
5. **What a cookie holds is shown to nobody.** The values go from the core to the engine over the engine's own connection. They are in no answer, no event, no error and no log, and neither are the names of the cookies. What an engine says when it fails is not passed on, for it could quote.
6. **Firefox's folder is only read.** The core copies the database, and the file beside it with what was written last, into a folder that the person alone can open. It reads the copy and deletes it, however that ends. A copy that a killed core has left goes at the next start.
7. **An engine is asked something that names no page.** This changes ADR 0055, decision 7, by which an engine answers for a page alone. `host/browser/signIns/put` and `host/browser/signIns/forget` go to an engine of the web, before any page is open. The engine for this computer does not take them. They are not in the interface of the agents' runner, and the core turns down whatever that interface does not name.
8. **It counts once it lasts.** Servo writes its cookies when it ends, and only when it ends well. So the core starts an engine that does not run, gives it the cookies, ends it, and notes the site when that went well. An engine with pages open keeps them, and the row says `pending` until that engine has ended well. If it does not, the row goes on saying it, and the person takes the site over again. Gecko writes by itself.
9. **What an engine may have can be seen and taken away.** If one engine has taken the cookies and the next fails, the person hears that it failed and still gets the row.
10. **A site that was taken away stays away.** An engine with pages open forgets in memory, and if it is killed then, the old file counts again. So the core keeps a note, and tells the next program before its first page. The note goes when the engine has written it down.
11. **The core's note is a file of its own** (`sign-ins/taken.json`): site, engine, time. It is not in the settings, which other programs read. Where all data of an engine are cleared, its rows go too.

## What does not work

- **A sign-in that Firefox keeps only until it is closed.** It is not in the file. Coy says that there is nothing to take over, and the person signs in in Coy.
- **Sites that keep their token in `localStorage`** or in another store of the page. The cookies come over, and the site still asks for a sign-in.
- **Containers.** What Firefox keeps for a container stays there, and so does what a site has inside another one.
- **Sites that look at more than the cookie.** Some see that the same sign-in comes from a second browser and end it, and then the person is signed out in Firefox too. The screen says so before the first press.
- **The sign-in does not stay in step.** Signing out in Firefox may end it at the site, and a new one there does not come over by itself.
- **Gecko that is installed later** has not got what was taken over before. The site has to be taken over again.

## Considered

- **Chrome and Edge as well.** They bind their cookies to their own program, and getting round that is what malware does (ADR 0056). The add-on is the way there.
- **All sites at once.** One press, and what many ask for. Whoever then gets hold of an agent has the person's whole life on the web.
- **A list to choose from, on the screen alone.** Easier than typing. But it would show the person's history to whoever looks at the screen, and it would be one more place that has it.
- **The add-on reads the cookies.** It would need the permission `cookies` for the site, in each browser, and would have to run. The file is there also when Firefox is closed.
- **Ending an engine that has pages, to be sure at once.** The person or an agent would lose what is open.

## Consequences

ADR 0056 says of taking over cookies that it would be every site at once. That holds for a browser's whole store, and here it is one site that the person has named.

A clean end can now be told from another: the program says it with its exit code. When the core ends, its engines get two seconds to end well. Until now it killed them at once, and whoever had signed in on a page that was still open was signed out after the next start, by hand or taken over. An engine that needs longer is killed, and a site that was `pending` then has to be taken over again.

Servo 0.9 keeps 150 cookies of a site. The ones used last go in last, so they stay.
