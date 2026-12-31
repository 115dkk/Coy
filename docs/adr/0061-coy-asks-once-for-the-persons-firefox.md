---
status: accepted (2026-12-31)
---

# Coy asks once for the person's Firefox, and starts it

ADR 0056 has the person offer a tab in the browser and accept it in Coy, and leaves a closed Firefox alone. The owner used it on 2026-12-31 and found
two things missing. An agent has work to do also when Firefox is off, or when nobody has a tab ready for it. And whoever is away from the computer
can answer Coy on the phone, but cannot press a button in the Firefox at home. The press in the browser protects nothing that the answer in Coy
does not protect as well.

## Decisions

1. **Coy asks, once, and that is the whole consent.** An agent asks for a site (`open` with `own:true` and a `url`) or for the tab in front
   (`own:true` alone). The core raises an ordinary approval of that call. So it stands in the conversation, a phone shows it and is notified of
   it, and the first answer counts, wherever it is given. In Firefox the add-on asks nothing.
2. **The question names what it is about.** For a site it shows the address without its query. For the tab in front it shows the origin first and
   then the title, which is the page's own word. The agent learns of neither before the answer.
3. **Neither the auto mode nor an allowance for the tool answers it.** It is about the person's sign-ins, not about one call. An automation is
   refused before anybody is asked, as in ADR 0056. While the question stands no agent may use the computer's mouse and keys, as with every card about a
   page. What the operator has ruled out, an address or an action (`COY_BROWSER_*`), is refused before the question too.
4. **"Always allow" keeps the site**, in the list of ADR 0056, decision 9, and the settings take it away again. That, and switching Firefox off, also stops an
   opening that was allowed and still waits for its turn. The tab in front can only be lent once.
5. **Coy starts a Firefox that is off**, as the person starts it: without an address, minimised where the system lets it, with their own tabs or start
   page. The page comes in a tab of its own behind them. When the agent is done the add-on closes that tab, unless the person is at it or has used
   it in the last minute. **Firefox stays on.** Its last session can be brought back only until it ends once more, so a Firefox that Coy ended
   again could cost the person their tabs.
6. **A Firefox that runs without its add-on is not started.** That would only bring up one more window. The agent is told, and after a start without
   an answer Coy waits half an hour before the next one, as with the other browsers.
7. **In Firefox the add-on has access to all sites from its installation on**, and stays connected to Coy for as long as Firefox runs. Without the
   first it could not open a page by itself, and without the second Coy could not reach a Firefox that is there. It does nothing with either until
   the core asks, and it looks at no tab but the one asked for. One origin for each share holds as before, checked on both sides.
8. **The way from the browser stays.** The press on the add-on's button offers a tab as before, for whoever starts there. That offer comes without a
   conversation, and the answer in Coy says which one gets it.
9. **Chrome and Edge stay as they are.** Their add-on gets a site from the browser when the person ticks the box, and Coy opens it in a window of its
   own.

## Considered

- **An answer to each site in the browser as well.** It is what the owner asked to be rid of. The add-on's wide access stands in the dialog of its
  installation, and can be taken away in `about:addons`.
- **Showing the agent the list of open tabs**, to choose from. It is the person's history of the day. An agent that knows what it needs asks for the
  address, and the sign-in is the same in a new tab.
- **Starting Firefox with a debugging port** (Marionette, WebDriver BiDi). It works without an add-on and could press keys. It also gives the whole
  browser to every program on the computer, as ADR 0056 says of Chrome's.
- **Starting Firefox without a window** (`--headless`). It holds the person's profile, and their own start then only says that Firefox is running already.
- **Asking before a Firefox is started and again for the site.** It is one thing to the person: this site, in my Firefox.

## Consequences

A released Firefox keeps an add-on only when Mozilla has signed it. One that is loaded by hand is gone with the next restart, so Coy can start such a
Firefox but does not reach it, and says so. **Coy opens a closed Firefox only once its add-on is signed and installed.** With a Firefox that
is running, all of this works with the add-on loaded by hand.

The browser tool is there as soon as Firefox is switched on in the settings, also on a computer whose own engine does not start.

An agent still does in such a tab what ADR 0056 lets it do, and in one that it has opened it can also go to other addresses of the same origin. A page
that insists on a real key press stays with the person.

`coy` runs for as long as Firefox does. A core takes only a `coy` of its own version, so after an update the older one ends as soon as Firefox's
registration names another program, and the add-on starts that one by itself. A phone can update Coy while nobody is at the computer (ADR 0058).
The add-on that Firefox has loaded may stay older until Firefox starts again. What it does not know yet it refuses, and the agent is told so.
