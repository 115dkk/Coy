---
status: accepted (2027-01-02)
---

# rhwp lays out Hangul documents

Korean offices and schools write `.hwp` and `.hwpx`. Coy reads and fills them with the crate `rhwp`, and could not show one: LibreOffice and Microsoft Office do not open today's files, and Hancom Office has no way in for another program that Coy could use. So the reader said "Binary file", and the agent told the person to open the form in Hangul and look whether everything fits.

`rhwp` lays pages out as well. Of 17 documents with text, tables, formulas and scanned pictures, seven came with the PDF that Hancom Office had printed of them: the number of pages is the same in all seven, and in those that were looked at the lines end at the same words. The letters differ where this computer lacks Hangul's fonts.

## Decisions

1. **Hangul documents need no other program.** The line for LibreOffice in the settings does not concern them.
2. **Only the pages that are looked at are drawn.** A page takes between a tenth of a second and nine tenths (four documents, 1200 pixels wide), and documents of 46 pages are ordinary. The opened document is kept for a minute, one at a time, and the pages where those of the other documents are kept.
3. **A page is drawn from `rhwp`'s SVG, larger than it is shown, and made smaller.** By way of a PDF it took longer and looked less like Hancom's print. Without the larger size thin lines and the letters of a scanned picture lost strokes, most of all in a narrow pane.
4. **The agent sees the pages of a form before it is saved** (`render`), and can write the whole document as a PDF. It cannot write Word from it.
5. **A document comes from anyone.** It is laid out in the extension host, which may be ended, never in the core. No picture is loaded by a path or an address. Paper of more than 72 inches, more than 2000 pages, and pictures that claim a giant size are refused before they are drawn, and a document that is not done in five minutes is given up.
6. **A font that a document names and that is not here is replaced by one that has Hangul**: a serif or a sans of this computer, whichever the document's own is. `rhwp` names one family for each system, and where that is missing it leaves a line out whole, with its digits, so that a table stood there empty. A computer without any such font is told so, and gets no page. A variable font is the last choice, because it is drawn at its lightest.
7. **A password goes with the one request**, and nothing of such a document is kept.

## Not known yet

- How it looks on a real Windows with Hancom's own fonts.
- Documents with charts, video or macros. None was among the 17.
