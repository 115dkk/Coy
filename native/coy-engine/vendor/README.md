# Patched upstream crates

Each folder is the crates.io release named below with a Coy change marked `// Coy:` in the source. `Cargo.toml` of the engine's workspace applies them with `[patch.crates-io]`, and `native/core/vendor/audit-bases.lock` lists that release for the dependency audit, which passes over a patched copy. Drop a copy (and both entries) once Servo has what it is for.

| Folder         | Release              | Licence | Change                                                                                                                                                                                                                        |
| -------------- | -------------------- | ------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `servo-fonts`  | `servo-fonts` 0.9.0  | MPL-2.0 | On Windows a font family is found by its name in any language (see "Names of fonts" below). On Linux the system says which font has a letter that a page's fonts lack.                                                        |
| `servo-net`    | `servo-net` 0.9.0    | MPL-2.0 | A program may set a rule for addresses, hears where a redirect leads and why a load failed, and can have cookies written at once (see "The rule for addresses", "Redirects", "Failed loads" and "Cookies on the disk" below). |
| `servo-script` | `servo-script` 0.9.0 | MPL-2.0 | A cursor in an empty field is no selection of everything, and the faint words in the field are never painted as selected (see "Empty fields" below).                                                                          |
| `webdriver`    | `webdriver` 0.54.0   | MPL-2.0 | It asks for no old `cookie` any more, which it does not use (see "WebDriver without the old cookies" below).                                                                                                                  |

The Mozilla Public License covers each file by itself, Coy's new one among them, and every one of them says so in its head. Whoever gets the engine is told where these sources are: in `LICENSES/rust-crates-engine-NOTICE.txt`, which lies in every release, and in `NOTICE.md`.

## Names of fonts

Servo lists the font families of Windows by their names in the language of the system, and looks each up by the one name that a page or its own list of fallbacks has. For Korean letters that list says `Malgun Gothic`. A Korean Windows calls the family `맑은 고딕`, so nothing was found, and every letter that the page's own fonts lacked was an empty box (seen by the owner on 2026-12-25; Servo has a note of it, "Issue #188"). The same holds for the Japanese and Chinese fonts of those systems.

`system_font_service.rs` asks Windows now for a name that is not in the list, and DirectWrite knows each family by all of its names (`has_family` in `platform/windows/font_list.rs`, with the test).

On Linux Servo has a list of names as well, and for Korean the list has two of Noto's fonts. A system with another Korean font, such as Nanum
Gothic, showed boxes. `fallback_font_families` in `platform/freetype/font_list.rs` asks fontconfig now which family has the letter, after the
names that Servo knows. So it also finds the fonts that lie beside the engine (`coy-engine-fence`, `linux/fonts.rs`).

## The rule for addresses

A page of the web may ask for `http://localhost:3000/` or the router's page, as a picture, by script or through a frame, and Servo asks nobody whether it may connect there. A program that sets a rule (`address_rule::set_address_rule`, before Servo starts) is asked for each address. Without a rule everything is as it was. The copy does not know which addresses are of the web: Coy's rule is the crate `coy-engine-reach` ([ADR 0030](../../../docs/adr/0030-the-web-gets-an-engine-of-its-own.md)).

All that Servo 0.9 connects for a page is made in two places, and both ask:

- **`connector.rs`**, for everything that goes over HTTP. hyper's connector asks a resolver for a name and none for an address that is written out. So the resolver passes on what the rule leaves of an answer (an error if that is nothing), and the written address is judged before hyper gets it. Both come after Servo's own table of hosts (`HOST_FILE`). hyper connects to the addresses that it was given and looks up nothing twice.
- **`websocket_loader.rs`**, which connects by itself. It connected by the name, and does so now to the addresses that were judged.

A proxy that the person has set is reached wherever it is, by a connector that asks nobody. Behind it an address that is written out is judged all the same. Where a name leads only the proxy sees. Web sockets go past the proxy, as in the release.

`address_rule::try_to_connect` opens a connection in either of the two ways, for a program that wants to see its rule hold. Coy's engine does that before it shows the web.

On Windows there is a third one, which is not Servo's: the system, asked to judge a certificate, fetches what the certificate names. Coy's engine for the web does not ask it (`adapter.rs` of `coy-engine`).

## Redirects

Before a load Servo tells the program of it, which may answer in place of the server. For a redirect it named the address that was asked for first, so nobody could refuse the one that it leads to before that server was asked. `request_interceptor.rs` names that one now. It is one word.

## Failed loads

In place of a page that could not be loaded Servo shows one of its own, in English, which says `client error (Connect)` for a name that leads nowhere as for a certificate that has expired. A program that sets a listener (`failed_load::set_listener`, before Servo starts) hears of the page itself, not of a frame nor of what a page loads: for which view, who was asked last, and why. It hears that before Servo's own page is there.

- **`failed_load.rs`** reads the reason out of the error of the connection, whose kinds are wrapped in one another. It is pure, and so is tested with made up errors for what no test can bring about, such as an old certificate.
- **`http_loader.rs`** hands the error over, for all that Servo keeps of it is its first line. **`fetch/methods.rs`** tells of what goes wrong without a connection, such as redirects without an end.
- **`address_rule.rs`** marks the error of a name that was not found, and **`connector.rs`** has a kind of its own for what goes wrong on the way through a proxy.

## Cookies on the disk

Servo writes `cookie_jar.json` when it ends. If the program is killed instead, a sign-in since it started is lost, and one that was taken away
can come back. **`kept_cookies.rs`** looks at the public jar every five seconds and replaces the file if the jar has changed. The program can ask
for that at once (`kept_cookies::write_now`), before it says that it has taken a sign-in or forgotten one. **`resource_thread.rs`** gives it the
public jar alone and has it write once more at the end. The file is the same one that Servo reads.

## Empty fields

Servo writes a field's selection down for the layout without a bound that lies at an end of the text. In an empty field both ends are one place, so the cursor there became a range without bounds, which means everything. The words that stand in an empty field (`placeholder`) get the same range, and so were painted as selected, in blue, or in grey while the page has no focus, and the cursor was missing (seen by the owner on GitHub on 2026-12-29).

The two changes, in `dom/html/form_controls/text_input.rs` and `input_type/text_input_widget.rs`, are those that Servo itself has on its main branch after 0.9.0. The step `hint` of the engine's self test looks at the pixels. The crate is large, and only for this. Drop it with the next Servo.

## WebDriver without the old cookies

`webdriver` 0.54.0, the newest release, asks for `cookie` 0.16, which has an advisory (GHSA-8wcq-xq25-7fhm), and uses nothing of it but the line `extern crate cookie;`. Servo itself has 0.18. The copy leaves out that line and the dependency. What the advisory is about, private cookies, was never compiled in. Drop the copy once a release of `webdriver` asks for `cookie` 0.18.3 or for none.

## To look at with a new Servo

- Whether anything else connects: `TcpStream`, `UdpSocket` and `lookup_host` in all crates of Servo. WebRTC and the server for developer tools do, and are switched off by default.
- `cargo test -p servo-net` in the folder above, which needs neither SpiderMonkey nor a display. It loads a picture and a web socket by all of Servo's own way there, with the rule and without, and follows a redirect, and loads pages that are not there. What comes of a page is in the self test of `coy-engine` (`reach`).
- `cargo test -p servo-fonts` on Windows and on Linux, for the names of fonts and for the letters that a font lacks.
- The releases' own tests are left out, and with them the crates and fonts that they need.
