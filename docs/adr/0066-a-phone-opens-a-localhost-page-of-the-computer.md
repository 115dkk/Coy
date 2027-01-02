---
status: accepted (2027-01-01)
---

# A phone opens a localhost page of the computer

An agent that builds a web page ends with an address such as `http://localhost:5173`. On the phone that address is a link to nothing. The page runs on the computer, and the person who gave the work by phone cannot see it until they are back there.

Mixdog has solved this for its own phone: the page's requests are cut into records and travel inside the one encrypted conversation, and a service worker puts them together again. Coy's phone has what that design had to do without. It reaches the computer over TLS with pinned keys ([ADR 0023](0023-the-phone-reaches-a-gateway-in-the-core.md)) and makes a connection of its own for each file. A page can have connections of its own as well, and then nothing has to be taken apart.

## Decisions

1. **A connection of a page is a third kind of connection,** named `coy-page/1` in the TLS handshake, beside the conversation and the files. The phone says in one line which port it wants, the core answers in one line, and from there the bytes of both sides pass as they are. HTTP, WebSockets and server-sent events work without the core knowing of them.
2. **Only the computer itself can be reached.** The phone names a port and no host. The core connects to `127.0.0.1` and then to `[::1]`, never to another computer of the network.
3. **Coy's own listeners are not shown.** The core looks at the program behind the connection, with the guard that Mixdog has written for its phone: the core, the memory's database, the local models and the engines are refused, and so is a program that cannot be told.
4. **On the phone the page is drawn by the system's WebView, and its requests go through a proxy inside the app.** The address stays the one of the computer. So links with a full address, cookies, WebSockets and a second port of the same project work, and the browser treats `localhost` as a secure origin, as at the computer.
5. **The proxy asks for a password.** Every app on a phone can connect to `127.0.0.1`. The proxy has a random port and a random password that live as long as the page is open, and the app gives them to its own WebView alone. The WebView does not say whether a proxy or a page asks for a password, so the proxy asks under a random name as well, and a page that asks gets nothing. The proxy passes on nothing but requests for the computer itself. All other addresses are loaded directly.
6. **What a page keeps is kept for each computer.** `localhost:3000` is another page on every computer, and its cookies must not meet. Each computer has a browser profile of its own, which goes when the computer is removed. Where the system's WebView has no profiles, what was kept is cleared when another computer's page is opened.
7. **A page is opened by pressing its address in a conversation.** An address of another computer opens in the browser, as before. From within a page such an address opens in the same view, since a sign-in leads to another site and back. The address stands over the page all the time. Such a site can send requests to the computer's `localhost` for as long as it is open, as it can in a browser at the computer. That is accepted: a person gets there only from a page of their own, the core leaves its own programs out, and a proxy that refused them would also refuse the return of a sign-in and the second address of one project.
8. **Files of a page are not saved yet.** A download goes through the phone's own download service, which does not know the proxy. The app says so instead.

## What it costs

Each connection of a page is a TLS handshake, two round trips, and a page makes half a dozen of them. Chromium keeps them open and uses them again, so that is paid once. A phone may have 32 at a time. It opens three at once and no more, because the gateway lets in only four sockets of one address that have not proved a key yet. A browser that asked for six lost one of them now and then.

An older computer does not know the third kind and closes the connection. The phone then says that Coy on the computer has to be updated.
