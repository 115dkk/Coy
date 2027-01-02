package dev.dkk115.coy.ui

import android.graphics.Bitmap
import android.graphics.Paint
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.core.graphics.createBitmap
import dev.dkk115.coy.markdown.MarkdownText
import dev.dkk115.coy.model.SeenKind
import dev.dkk115.coy.model.SeenTrouble
import dev.dkk115.coy.model.TextLines
import dev.dkk115.coy.ui.reader.Drawn
import dev.dkk115.coy.ui.reader.PagesShown
import dev.dkk115.coy.ui.reader.PagesView
import dev.dkk115.coy.ui.reader.ReaderActions
import dev.dkk115.coy.ui.reader.ReaderScreen
import dev.dkk115.coy.ui.reader.ReaderShown
import dev.dkk115.coy.ui.reader.Seen
import dev.dkk115.coy.ui.reader.rememberReaderState

/** A release script, as somebody would have one. The line that is named is the long one. */
private const val SCRIPT = """import { execFile } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';

/** The notes of a release, in each language that the app has. */
export async function notes(version) {
  const since = await lastTag();
  const commits = (await log(since)).filter((commit) => !commit.subject.startsWith('chore'));
  for (const language of ['ko', 'en']) {
    await write(language, commits);
  }
  return { version, count: commits.length };
}
"""

private const val NAMED = 127

private fun script() = TextLines("release.mjs").apply { add(SCRIPT.repeat(30)) }.pieces

private fun Shown.guide() = say(
    """# 릴리스 안내

릴리스 노트는 `scripts/notes.mjs`가 커밋 기록에서 만듭니다. 쓰는 법은 [설정 안내](../설정.md)에 있습니다.

## 순서

1. 태그를 만듭니다.
2. [`scripts/release.mjs`](../scripts/release.mjs)를 실행합니다.
   - 커밋 제목이 `chore`로 시작하면 빠집니다.
3. 초안을 확인하고 게시합니다.

> 게시한 뒤에는 태그를 옮기지 않습니다.

| 언어 | 파일 | 상태 |
| --- | --- | --- |
| 한국어 | `notes.ko.md` | 완료 |
| 영어 | `notes.en.md` | 검토 중 |

```js
await notes('1.4.0');
```

![릴리스 흐름](흐름.png)
""",
    """# Anleitung zum Release

Die Release Notes erzeugt `scripts/notes.mjs` aus der Commit-Historie. Mehr dazu in den [Einstellungen](../Einstellungen.md).

## Ablauf

1. Ein Tag anlegen.
2. [`scripts/release.mjs`](../scripts/release.mjs) ausführen.
   - Commits, deren Betreff mit `chore` beginnt, fallen weg.
3. Den Entwurf prüfen und veröffentlichen.

> Nach der Veröffentlichung wird das Tag nicht mehr verschoben.

| Sprache | Datei | Stand |
| --- | --- | --- |
| Koreanisch | `notes.ko.md` | fertig |
| Englisch | `notes.en.md` | wird geprüft |

```js
await notes('1.4.0');
```

![Ablauf des Releases](Ablauf.png)
""",
)

private fun markdown(text: String) = Seen.Text(TextLines("RELEASE.md").apply { add(text) }.pieces, 2, MarkdownText(files = true).read(text))

/** A page as a computer makes one: black on white, with a heading, lines and a table. */
private fun Shown.paper(page: Int, width: Int = 1_080): ImageBitmap = createBitmap(width, (width * SHAPE).toInt(), Bitmap.Config.ARGB_8888)
    .apply {
        val canvas = android.graphics.Canvas(this).apply { drawColor(android.graphics.Color.WHITE) }
        val edge = width * 0.1f
        val ink = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = android.graphics.Color.rgb(0x22, 0x22, 0x22) }
        ink.textSize = width * 0.045f
        ink.isFakeBoldText = true
        canvas.drawText(say("2026년 4분기 보고서", "Bericht 4. Quartal 2026"), edge, edge * 1.4f, ink)
        ink.isFakeBoldText = false
        ink.textSize = width * 0.02f
        val line = say("이번 분기에는 주문 처리 시간을 줄이고 결제 오류를 고쳤습니다.", "In diesem Quartal wurden Bestellungen schneller bearbeitet als zuvor.")
        repeat(14) { canvas.drawText("${page + 1}.${it + 1}  $line", edge, edge * 2.1f + it * width * 0.036f, ink) }
        val top = edge * 2.4f + 14 * width * 0.036f
        repeat(7) { row ->
            ink.color = if (row % 2 == 0) android.graphics.Color.rgb(0xE4, 0xEC, 0xF7) else android.graphics.Color.WHITE
            canvas.drawRect(edge, top + row * edge * 0.45f, width - edge, top + (row + 1) * edge * 0.45f, ink)
        }
    }.asImageBitmap()

private const val SHAPE = 1.414f

/** Black and white strokes, and nothing between them. */
private fun strokes() = createBitmap(900, 600, Bitmap.Config.ARGB_8888).apply {
    val canvas = android.graphics.Canvas(this)
    val ink = Paint(Paint.ANTI_ALIAS_FLAG).apply { strokeWidth = 24f }
    repeat(6) {
        ink.color = if (it % 2 == 0) android.graphics.Color.BLACK else android.graphics.Color.WHITE
        canvas.drawLine(80f, 80f + it * 88, 820f, 80f + it * 88, ink)
    }
}

private fun reader(name: String, folder: String = "D:\\work\\coy\\docs", kind: SeenKind? = null, more: Shown.(ReaderShown) -> ReaderShown): Screen =
    { shown, _ ->
        val state = remember { shown.more(ReaderShown(shown.name, name, folder, kind)) }
        ReaderScreen(state, ReaderActions())
    }

private fun trouble(why: SeenTrouble, name: String = "보고서.docx") = reader(name) { it.copy(trouble = why) }

/** A file of a computer in every state. */
internal val READER: Map<String, Screen> =
    linkedMapOf(
        "reader-line" to
            reader("release.mjs", "/home/mina/work/coy/scripts", SeenKind.Text) { it.copy(seen = Seen.Text(script(), 3), line = NAMED, copies = true) },
        "reader-markdown" to reader("RELEASE.md", kind = SeenKind.Markdown) { it.copy(seen = markdown(guide()), copies = true) },
        "reader-source" to reader("RELEASE.md", kind = SeenKind.Markdown) { it.copy(seen = markdown(guide()), line = 9, copies = true) },
        "reader-empty" to reader("notes.txt", kind = SeenKind.Text) { it.copy(seen = Seen.Text(emptyList(), 2)) },
        "reader-picture" to
            reader("설정 화면의 새 배치를 그린 그림 (최종 2).png", kind = SeenKind.Picture) {
                it.copy(seen = Seen.Picture(Drawn(strokes().asImageBitmap()), 900, 600))
            },
        "reader-document" to
            { shown, _ ->
                val pages = remember { PagesShown(12, mapOf(0 to SHAPE), mapOf(0 to shown.paper(0)), awaited = 1) }
                Box(Modifier.fillMaxSize()) { PagesView(pages, rememberReaderState(null), ReaderActions(), signed = true) }
            },
        "reader-document-missing" to
            reader("2026년 4분기 보고서.docx", kind = SeenKind.Document) {
                it.copy(seen = Seen.Document(PagesShown(3, mapOf(0 to 0.5625f), mapOf(0 to paper(0)), missing = setOf(1))), stays = SeenTrouble.Away)
            },
        "reader-page" to
            { shown, _ ->
                val pages = remember { PagesShown(12, mapOf(0 to SHAPE), mapOf(2 to shown.paper(2)), sharp = 2 to shown.paper(2, 2_400)) }
                ReaderScreen(
                    ReaderShown(shown.name, "2026년 4분기 보고서.docx", "D:\\work\\coy\\docs", SeenKind.Document, Seen.Document(pages)),
                    ReaderActions(),
                    state = rememberReaderState(null, enlarged = 2),
                )
            },
        "reader-preparing" to reader("2026년 4분기 보고서.docx", kind = SeenKind.Document) { it.copy(isSlow = true) },
        "reader-password" to reader("급여 명세.pdf", kind = SeenKind.Document) { it.copy(seen = Seen.Locked(wrong = false)) },
        "reader-password-wrong" to reader("급여 명세.pdf", kind = SeenKind.Document) { it.copy(seen = Seen.Locked(wrong = true)) },
        "reader-unshown" to reader("coy-0.27.0-windows-x64.zip", kind = SeenKind.Other) { it.copy(seen = Seen.Nothing(184_300_000)) },
        "reader-no-office" to trouble(SeenTrouble.NoOffice),
        "reader-damaged" to trouble(SeenTrouble.Damaged("soffice exited with 77: source file could not be loaded")),
        "reader-old" to trouble(SeenTrouble.OldComputer),
    )
