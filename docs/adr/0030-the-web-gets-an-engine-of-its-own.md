---
status: accepted (2026-12-24). The web is open since 0.2.0, and can be switched off
---

# The web gets an engine of its own

The page tab shows pages of this computer. ADR 0029 fences the engine in, gives it a token that is good for showing pages alone, and names what is left before the tab may show the web. This is that rest, and how a tab goes from the one to the other.

## Decisions

1. **Two engines of one program.** The core starts `coy-engine` once for pages of this computer and once for the web, each when it is first asked for and ended when nobody has a page of it any more. Each has a profile, a host id, a token and a count of failed starts of its own. A page of the web that takes its engine over finds neither the cookies nor the contents of the person's own pages there. The core's start line says which of the two the program is, and the program judges every address by that. The desktop names the one that it wants when it asks for a page. The core judges no address.
2. **What each shows as a page.** The engine of this computer: what it shows now. The engine of the web: `http` and `https` at a public name or address. When a page leads to the other side, its engine does not load it and tells the desktop, as now. Two kinds of address belong to neither and go to the person's own browser: a device in the home network, and a name that leads to this computer or to the house without saying so (one from the `hosts` file, or a company's own).
3. **The web does not reach into the house.** Servo has no rule for this: a page of the web could load `http://localhost:3000` or the router's page as a picture, by script or through a frame. The engine of the web makes no connection to this computer, nor to private, shared, link-local, unique-local, multicast or unspecified addresses, an IPv4 address inside an IPv6 one included. The rule stands where the connection is made. It judges the address that a name led to, and one that is written out, so a name that leads to the house is refused whoever answers for it and as often as it changes its mind.
4. **Servo's `servo-net` is patched, as little as possible.** Coy keeps a copy of it, as it does of GPUI. Three changes: a rule for addresses that Coy sets when it starts (the connector without a proxy asks it, after Servo's own table of hosts), the same question in the loader of web sockets, which connects by itself, and one word where Servo tells of a load: it names the address that a redirect came from, and is to name the one that it leads to. With the last one the gap of ADR 0009 is closed as well, for a redirect is judged before anything is asked of the other side. The rule itself and its tests are in a crate of Coy's that is built without Servo.
5. **One tab, two engines.** A tab goes from one to the other in place. It keeps the row of its stations, so "back" leads over the change: within an engine that engine goes back, and from its first page the tab goes to the station before, by its address and loaded anew. A sign-in that leaves `localhost` and comes back to it by a redirect works like this, with the cookies of both sides where they belong. What a form has sent is lost at the change, and the page is asked for without it.
6. **What the web asks for and does not get, for now:** place, camera, microphone, notifications, windows without a tab, downloads, video and sound. A download is offered to the person's own browser. A wrong certificate gives an error and no way past it.
7. **The person's own browser stays one press away** in every tab, because Servo cannot show everything. Sites that are known not to work open there from the start, until there is a second engine (ADR 0002).
8. **The desktop says when a page is gone.** The core ends an engine by the word of the desktops that have pages, and by the end of their connections, and no longer by the engine's own word alone.
9. **On Windows each engine has a name of its own** in the list of its token, and the folders of the other one deny that name. Both engines belong to the person's session, which opens the folders of either now.
10. **The engine proves its rule before it claims**, as it proves its fence: the one of the web tries this computer's own address, written out and by a name, and shows nothing when one of them lets it in.

## Why no other connection needs the rule

All that Servo 0.9 connects is in `servo-net`: the connector and the loader of web sockets. WebRTC is switched off by default and comes with a media library that Coy does not build in. The server for developer tools is switched off by default. Whoever turns one of them on has to give it the rule first.

On Windows the system connects as well. Asked to judge a certificate, it fetches what the certificate names (its issuer, whether it was withdrawn), from any address, and a page's server writes its own certificate. So the engine of the web has Servo's own judge there, with the authorities that Mozilla trusts. An authority that a company or a virus scanner has put into the system does not count in it, and a page behind one fails. The other way is a change to `rustls-platform-verifier`, so that Windows judges by what it has and fetches nothing.

## Found in the first step, the engine (2026-12-25)

- **A house with IPv6 has public addresses.** Every device in it has one, this computer too, and a page's server sees the one that it was asked from. By the number they are of the web. So the rule also asks from which address the system would send (nothing is sent for it), and refuses that one and, with IPv6, all that begin with the same 64 bits.
- **Servo's page about a wrong certificate has a button that lets it pass.** The engine of the web refuses what the button asks for.
- **What Servo has for place, camera, notifications and the like is switched off or not built in.** Where a page could still ask, no answer means no. The list is in `native/coy-engine/README.md`.
- **A name that leads into the house gives an error in the tab** and does not go to the person's own browser by itself, as decision 2 has it: the engine learns of it only when it connects, and Servo tells the program nothing of a load that failed. A name that says so itself (`nas.local`, `wiki.corp`, a lone word) is told apart before.

## Found in the second step, the desktop (2026-12-25)

- **The desktop opens the web when it is started with `COY_WEB_IN_TAB=1`**, for the trial. Without that the tab behaves as before, words included. One function says so (`web_is_open` in `workbench/page/leads.rs`), and it alone changes once the trial has passed. Since the third step a switch in Settings, General, does the same ("Open websites in page tabs", off at first and marked as a trial), so that people can try their own sites on their own networks. The feature `the-web` of the desktop and of the page link is gone.
- **Pages are kept at the core by the connection they were asked for on**, and the client comes back by itself after its connection was lost. So each page is asked for again then, by its name and with its engine. This held for pages of this computer before there was a second engine.
- **Whoever is signed in already does nothing on the page that signs them in.** It sends them back at once, and nobody has clicked in it. So what the person did up to ten seconds before counts as well, but only for the server on this computer that they came from. For any other address of this computer the page of the web has to be clicked or typed in.
- **A page that leads on by itself is no station.** Going back to it would lead on again. That is a page that nobody has touched and that has nothing to go back to within its engine.
- **A tab that pages have sent to and fro more than five times in ten seconds stays where it is** until the person does something.
- **A link that asks for a tab of its own gets one, whichever engine shows it.** The engine says `Open` for both (`coy-page-link`), and the page stays where it is. As long as the web is closed, such a link goes to the person's own browser, as any to the web.
- **Within the web only the engine sees where a link leads.** When it is a site that is known not to work, the desktop learns of it with the address and stops the load. A request or two has gone out by then.

## Found in the third step, the trial (2026-12-25)

- **A page that could not be loaded was told of by Servo's own page**, in English and with the same words for a name that leads nowhere, a server that is off and a certificate that has expired. So `servo-net` has a fourth change: it tells the engine why (`vendor/README.md`). The engine does not paint Servo's page then, and the desktop says in its own words what has happened, with another try and the person's own browser beside it. For a wrong certificate there is no other way than that browser, which judges for itself. A name that leads into the house is told of in the same way.
- **A sign-in goes to the web and comes back** with the cookies of both sides, tried with a server on this computer and a redirect on the web. When the person had typed the address and its server sent the tab to the web at once, the way back waited for a button, for nobody had clicked in a page. An address that was typed, a link elsewhere in Coy and loading anew count now like a click, for that one server on this computer and for the same ten seconds.
- **Whoever tries sites wants to leave no sign-in behind**, above all on a computer that others use. A button in Settings, General throws away what pages have stored, for both engines (`browser/surface/clear`). The core does it, because an engine has its profile open for as long as it runs: it ends both, deletes their profiles, and lets nobody start one meanwhile. The tabs that were open load their pages anew.
- **The page itself was tried only by addresses that say where they lead.** The self test of the engine lets it go by a name of the web that leads to this computer as well, and there the rule for addresses alone stands in its way.

## The web is open (2026-12-25)

The owner typed a site into the tab of 0.1.0 and was told that only pages of this computer open there. The switch was in Settings, and nothing in the tab said so. The trial had shown by then that most of the sites of ADR 0002's table can be used, on Linux. So the web is open for everybody, and what a site needs that Servo does not have is found out by using it.

- **The switch stays** (Settings, General) and is on. When it is off, a website that is typed into the tab says so, and one button has it open there from then on.
- **Links in a conversation still go to the person's browser**, where they are signed in. The menu of the right button opens them in a tab.
- **What is said of an address that a tab cannot show** (a device in the home network, another kind of link) names that address, and no longer everything that the tab is not for.
- `COY_WEB_IN_TAB` is gone.

## In which order

1. The core and the engine: the two kinds, the rule, the names on Windows, the count of pages. A person sees no difference.
2. The desktop: the address field, the stations, what is refused, the words in every language.
3. The trial in the packed application on both systems, with the sites of ADR 0002's table, and with a page of the web that tries to reach the house in every way of decision 3. Then the web is opened.

## Known and left

- **A tunnel that makes up addresses.** Some programs for a VPN or a proxy answer every name with an address from `198.18.0.0/15`, which is kept for measuring devices and is refused. Behind one the web stays closed in the tab.
- **The router by the house's public IPv4 address.** Some routers answer there from inside with the page that they have for the house. No computer in it knows that address.
- **The engine of the web goes by the proxy that the core goes by** (Settings, then the variables, then the system), and the core tells it which one when it starts. Without that it went out beside the proxy, as the trial of 2026-12-25 showed: nothing opened where only the proxy may go out, and elsewhere the network saw what the person had set the proxy to hide. Servo cannot use a SOCKS proxy, and a proxy's password is not given to a process that shows pages of strangers: with either the engine does not start, and the tab says so. Where the system names a proxy for each host by itself, the web goes by the one for a host that is nobody's. Another proxy counts once no page of the web is open.
- **Behind a proxy only names can be judged**, and those are judged by the proxy. A proxy on this computer lets a name through that leads to the house. An address that is written out is refused all the same.
- **Names after a change of the network**, where `/etc/resolv.conf` is a file and no link: the core sees that it was replaced, and starts the engine of the web again for the next page. All of `/etc` stays closed, for the passwords in it.
- **An engine that was taken over can end the desktop on Linux 5.13 to 6.1**, by making a frame file shorter. The conversation is the core's and goes on. The desktop could copy frames by reading instead of mapping them.
- **An engine that was taken over reaches the house.** The rule is inside the process, and neither system can look at addresses for a single process without an administrator.
