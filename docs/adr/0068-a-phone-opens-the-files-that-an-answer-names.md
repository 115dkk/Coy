---
status: accepted (2027-01-02)
---

# A phone opens the files that an answer names

An agent ends with "I wrote `report.docx`, see `src/main.rs:120`". On the desktop both names can be pressed. On the phone they were words: whoever gave the work by phone could not see what had been made until they were back at the computer.

The core already had what this needs, for Mixdog's own phone: a paired phone may list a project, read its texts in parts, get a picture in the size of its screen, and get the pages of a document one by one. Coy's phone used none of it.

## Decisions

1. **What is a link is decided in one place.** The rules by which a name in an answer is a file (`file_links` in `coy-presentation`) are shared by the desktop and the phone's library. The library gives a finished answer twice, as the model wrote it and with its links, so that what is copied or carried on stays the model's.
2. **The phone reads what its projects hold, and nothing else.** A name is looked for in the folder in which the conversation works, which may be a worktree of its own, and a full path in the registered projects as well. The core checks every read again. Files that it hides from a phone, such as keys, look like files that are not there.
3. **It is a reader.** Text with its line numbers, Markdown as an answer looks, pictures, and the pages of Word, Excel, PowerPoint, PDF and Hangul files as the computer draws them. Nothing is edited, and no folder is browsed.
4. **The computer does the work of a large file.** A text comes in parts while the person reads on, a picture in the size of the screen, a page as wide as it is shown. A page that is too large for one message of the connection is asked for again at half the width. An SVG, which Android does not draw, comes as a picture (`fit.drawn`).
5. **A password is typed on the phone and goes with each page that needs it.** The app keeps it in memory while the file is open. The core keeps the pages of such a document in memory too, and a PDF with a password opens in the same way as the other documents now.

## What it costs

The first page of a Word document waits for LibreOffice or Microsoft Office on the computer, about two seconds here; the pages after it came in less than one. A phone holds about 48 MB of pages and asks again for the others.

An older computer lacks some of the calls. The phone then says that Coy on the computer has to be updated.
