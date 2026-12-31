---
status: accepted (2026-12-29)
---

# A person shares a tab of their own Chrome, Edge or Firefox

ADR 0055 lets a person share a tab of Coy's page view with one session. Most people are signed in elsewhere: in the browser that they use all day. They ask for it, and the ways that promise it (copying cookies, starting the browser with an open debugging port) give away every site at once.

## Decisions

1. **An add-on, one source for the three browsers.** It acts on a page with scripts of its own in the isolated world. It has no `debugger` permission, which would put a warning over every window and does not exist in Firefox. What it needs is asked for at the press: the tab that is open in Chrome and Edge, and in Firefox the site as well, which it gives back when the share ends. A site that is allowed for good (decision 9) stays.
2. **The person offers in the browser and accepts in Coy.** A press on the add-on's button offers the tab. Coy shows the offer over the session that is open, and there the person accepts or refuses it. The add-on never learns which sessions there are or what they are called. Either side ends the share with one press.
3. **What ADR 0055 says of a shared tab holds here**: one origin, one session, nothing that opens out of it, the questions before something is sent, no history, no other tab, no password. The add-on and the core both check the origin, each for itself.
4. **An agent can do less than in a tab of Coy's.** It sees the page as text and roles, reads and scrolls it, clicks on what it has seen and fills in a field. A click made by a script is not one of the person's: a page can tell, a file chooser does not open and the clipboard stays closed. The add-on never says that it pressed a key. There are no pictures, no keys, no scripts, no addresses to go to and no answers to a page's own questions. The tool says so when an agent tries, and the agent can ask the person or use a tab of its own.
5. **What the person has written stays.** An agent follows no link out of a page, and resets no form, while a text box holds what the person has written: a text that differs from the one the page came with, or that they have typed since the press. Single line fields do not count, because sites put values there themselves. What is sent waits for the person, as in a tab of Coy's. The person's own pointer and keys come before the agent's.
6. **`coy` carries the messages.** A browser speaks to a program that is registered for the add-on, and starts it itself. That program is `coy`, which knows from its arguments that a browser has called. It understands no page: it joins the core and hands messages on. Without a core it says so and starts none.
7. **The way in is narrower than an engine's.** `coy` asks the core for a token that is good for one connection with the rights of this ADR. The person's own token and this one stay in `coy`. When the connection ends, for whatever reason, its shares and offers end with it, and nothing brings them back.
8. **It is off until the person switches it on**, for each browser. The core then writes the registration for the program of the version that runs, and writes it anew after an update. Switched off, the registration goes and a connection that is there is closed. The setup removes them all with Coy.
9. **A site can be allowed for good, and then Coy opens it by itself, also in a browser that is off.** Nobody wants a browser to stand open for the time that they are away. When the person shares a tab they can tick that Coy may open this site from now on. The browser asks for the site, and Coy names it on the card that they accept. From then on an agent of any conversation can open an address of that origin, and nothing else, without anybody at the computer. What is sent, paid or deleted there waits for the person as before, or for the judge of the auto mode. The settings list these sites, each with a cross. An automation cannot use them yet.
10. **Coy starts Chrome and Edge with an app window for the one address** (`--app=<url>`), minimised where the system lets it. Tried in Chromium 158: a browser that was off comes up with this window alone, signed in as the person is, and ends when it is closed. The tabs that the person had open last come back at their next start. A browser that runs gets the window beside its own. The add-on knows a tab for Coy by three things: an app window, an allowed origin, and a core that says it has just asked for it. When the agent is done, the add-on closes the window, unless the person has worked in it. A site that has signed the person out leads to an address that the add-on may not see. It then tells the core that a new app window has come up, and not where it leads, and the core has that window closed when the site does not follow within 25 seconds. With two such windows nobody knows which one is Coy's, and both stay. A page that comes within a minute after its opening was given up is closed as well, and a window that leaves its site while an agent works there goes after 40 seconds. None of them is closed once the person has had it before them, and a web app that was there before the opening is never taken for Coy's. A browser whose add-on has not answered is not started again for half an hour.
11. **Firefox is not started.** It has no such window, and a start would bring up or replace the tabs that the person had. For a Firefox that is off, Coy takes the sign-ins of the sites that the person names into its own engine instead (a decision of its own, next).

## Amended: Firefox is asked for in Coy (2026-12-31)

[ADR 0061](0061-coy-asks-once-for-the-persons-firefox.md) replaces decision 11, and for Firefox decision 2 and the part of decision 1 about asking for the site at the press. An agent asks for a site or for the tab in front, the person answers once in Coy or on the phone, and Coy starts a Firefox that is off. Chrome and Edge keep what is said here.

## Considered

- **Keeping the browser in the background** (the permission `background` with `--no-startup-window`). It works without any window. But the browser then goes on after the person has closed it, for as long as the add-on is installed.
- **Starting it without a screen** on the person's profile. A browser that they start meanwhile hands its window to the one without a screen, and they see nothing.
- **Taking over the browser's cookies.** Chrome binds them to its own program, and getting round that is what malware does. It would also be every site at once.
- **The remote debugging port.** It gives any program on the computer the whole browser, and Chrome refuses it for the usual profile.
- **Choosing the session in the browser.** One window less to look at. But the add-on would have to be told the titles of sessions, and the consent would stand in a place that is not Coy's.

## Consequences

Pages that insist on a real click or key do not work with this. The person does that step, or shares the page in Coy.

An add-on reaches people through three stores. Each looks at every version, so the add-on and Coy cannot come out together: `link/hello` says which protocol the add-on speaks, and the core takes the last two.
