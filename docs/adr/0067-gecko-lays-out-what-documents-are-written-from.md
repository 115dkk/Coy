---
status: accepted (2027-01-02)
---

# Gecko lays out the HTML from which documents are written

An agent writes a new Word, PowerPoint or Excel file best by way of HTML: it writes a page with its styles, a browser lays the page out, and `mixdog-office-author` turns what the browser has measured into paragraphs, tables, shapes and charts that stay editable. Mixdog starts the person's Chrome or Edge for that. Coy took this away with ADR 0002, and since then `author` has answered that the engine is not available in this build yet.

A trial on 2027-01-02 ran eight documents through the real core, once with Chromium and once with the Gecko that Coy can already fetch (ADR 0040), unchanged: Firefox with its own remote agent, without a fence, opening the files by their `file:` addresses, over an adapter that was written for the trial:

| Format     | With Gecko                                                                                                                                                                                                          |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Excel      | The same sheets, formulas, merged cells and charts, and every word at the same place.                                                                                                                               |
| Word       | The same document once scrollbars take no room, but for single twips (0.05 pt).                                                                                                                                     |
| PowerPoint | The same shapes, text and charts, at most 0.6 pt apart. Gecko paints a picture of an element on white, where Chromium leaves the rest transparent. Two pictures, on black and on white, give the transparency back. |
| PDF        | The pages look alike. Headers and footers of `@page`, tags and bookmarks are missing, and digits and some Hangul of one family of fonts (Noto Sans CJK, which has PostScript outlines) cannot be copied as text.    |

`coy-gecko` itself has written three of them since, started by the core and behind its fence. The Word file is the same as Chromium's but for the time in it. In the Excel file each cell has the same content and the same look, and the charts are the same. In the PowerPoint file no word is more than 0.6 pt away, and pictures of elements keep their transparency without the two takes of the trial. One of the four pictures, a card with a shadow, has 2.75 pt more of empty margin on each side; what is seen of it is as large as before.

## Decisions

1. **Gecko lays the page out, for Word, PowerPoint, Excel and PDF.** Word's way prints the page as well, for the picture that stands beside the finished document, and Servo cannot print. The person's own browser is not used, as before.
2. **Coy finishes the PDF that Gecko has printed.** At first a PDF was refused, because a document whose numbers cannot be copied is worse than none. The cause is known now. Gecko prints through Cairo, which looks for the character of a glyph in the font's own table, and the forms of the space, the comma, the full stop and some letters that a font has for one language stand in no such table.
   - **Letters.** Coy knows the text of the document. A line of the print whose known letters stand in the text at one place, or at several that agree, says what its unknown letters are. Nothing is guessed: what stays unknown is told as a warning, and so are words that were painted as a picture or as outlines. The paint is not changed.
   - **Bookmarks and links.** Links to the headings are put into the page for the print, Gecko writes where they lead, and Coy makes bookmarks of these places and takes the links out again. Links into the computer are left out.
   - **Headers, footers and page numbers.** Gecko knows no margin boxes. Coy reads them from the stylesheets, has Gecko print a second document with nothing but them once the number of pages is known, and lays each of its sheets over the page. They take strings, `counter(page)` and `counter(pages)`. Anything else is refused by its name, and so are boxes of named pages, because nobody can tell which sheets such a page is on.
   - **Not there:** tags for screen readers. What Gecko writes of them is incomplete, and a wrong structure is worse than none, so it is taken out.
3. **The person installs Gecko, once.** The list Documents in Skills and plugins has a line for it beside LibreOffice, with the size. Switching the documents on does not fetch it, and `author` says where it is installed. It is the same Gecko as for pages, in the same folder.
4. **`coy-gecko` is the browser of the office code, and answers the eighteen calls of the DevTools protocol that this code makes, and no others.** ADR 0002 wanted messages of our own in place of that protocol, for the lane between the core and its engines. Here both ends are on one computer and one of them is Mixdog's code, which changes every week: a protocol of our own would mean keeping a changed copy of it. The program is started with `--layout`, says its address in the line that the core already waits for, and the address holds a key that is new with each start.
5. **A page for a document has no network, and no file of the person is opened by Gecko.** The program serves the document and what it shows under an address of its own, and its proxy lets nothing else through. It serves pictures, fonts and stylesheets, which it knows by their content, and refuses the rest. A link to another place of the computer is followed and one to a share is not. What the scripts measure names the files by their real addresses again. So Gecko stays behind the same fence as for a page of the web, and neither the fence nor the rule that no page loads `file:` changes.
6. **Each document has a container of its own**, without cookies or storage that outlive it, and a profile that is thrown away with the browser. The profile of the pages is not touched.
7. **The browser stays for a minute after the last document**, as the core has always kept it. It took about 430 MB when it was ready and 730 MB at most in the trial.
8. **`web_fetch` does not use it yet.** Its renderer hands every request of a page to the core and needs calls that are not among the eighteen. Until they are there it answers as before.
9. **Whoever uses Gecko lets go of it before it is removed or replaced**: the pages, the agents' pages and the documents. The core asks for the engine at each start of the browser, so none of this needs a restart.

## Considered

- **A page of Coy's own engines over the lane for agents (ADR 0055).** It has pages, scripts and pictures, and no printing, no second size, no page without a network, and it belongs to an agent's tab.
- **LibreOffice reads HTML.** It knows little of today's CSS, and the result is not what was written.
- **Gecko reads the files itself.** It would need a wider fence on Linux, whose list cannot leave a folder out, and a process that may read everything.

## Not known yet

- How it does on a real Windows and on ARM. The Windows parts are compiled and their tests run in CI, and no document has been written there.
- Whether Servo would do for PowerPoint and Excel, whose ways do not print. It was not tried. It would spare the download.
- Filters, blend modes and elements whose look depends on what lies behind them. Large decks.
