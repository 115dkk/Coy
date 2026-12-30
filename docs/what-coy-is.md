# What Coy is

**English** | [한국어](what-coy-is.ko.md)

Coy is a tool for using AI. The AI works on your computer with its files, its commands and its browser. Most of the care goes into writing code, but code is only one of the uses. I always keep one session around as an odd-job man for whatever comes up, and you are welcome to use Coy like that.

What it can do is in the [README](../README.md). This page is about why it is made the way it is.

## Make it yours

If Coy has a banner, the word on it is **custom**. Run it as it comes, or set it up first. Both are fine.

You decide on the model and how hard it thinks, on instructions that differ from model to model, on the plugins each agent gets, on hooks, on the commands that run without asking, on the rules of auto mode, and on the fonts. The instructions Coy ships with are there to be read and changed as well.

## Free code

Another word for that is freedom. Free as in the Free Software Foundation's free, not as in free beer.

I do not agree with the FSF on what follows from it, though. The FSF recommends copyleft: whoever changes the code and passes it on has to publish the changes on the same terms. I believe code is free when anybody can do what they like with it, and that includes taking it, building a closed product on it and leaving without a word of thanks. So Coy is under [Apache-2.0](../LICENSE). Keep the licence and the notices, mark the files you changed, and that is that.

If you find Coy under the GPL one day, it is because it had to take in code that is under the GPL ([ADR 0005](adr/0005-gpl-switch-when-zed-code-lands.md)). It will have been the only way, not a change of heart. Even then I do not plan to go around checking who keeps to it. The code that came in still belongs to the people who wrote it, though, and I cannot speak for them. Good luck, and may nobody pick a fight with you.

## Free from hardware

Coy has to run on a lousy computer too.

Every app built on Electron carries a Chromium of its own. Somebody wants to use one app, and you make their computer run another Chrome for it. I think that is wicked. It is why I put up with Tauri in earlier projects, since it at least does not ship a Chromium. But the WebView2 it uses on Windows [is based on Chromium as well](https://v2.tauri.app/reference/webview-versions/), and it is just as fond of memory.

So Coy's desktop app is a native one, without a browser under its screens.

There is still some way to go. On Linux you need a Vulkan driver, and a heavy web page takes a lot of memory in Coy too. The web engine ends when no page needs it.

## Are we GUI yet?

Say that you are writing a GUI in Rust and somebody will ask whether we are GUI yet. The joke has [a website of its own](https://areweguiyet.com/).

It was a joke with a point. All through 2025, and still in early 2026 when I started a whole row of Tauri projects, the Rust GUI libraries were either crude or not finished. [A survey of April 2025](https://www.boringcactus.com/2025/04/13/2025-survey-of-rust-gui-libraries.html) went through 43 of them and said of [GPUI](https://gpui.rs/), the one Coy uses today: "I'm not sure you're actually supposed to use GPUI at this stage." Tauri was the sensible choice then.

In December 2026 it is not that way any more. [GPUI 0.3](https://crates.io/crates/gpui/versions) came out on 9 December and [GPUI Kit 1.0](https://crates.io/crates/gpui-kit/versions), the library of components on top of it, on 14 December. On 20 December I settled on them for Coy. They are not flawless: Coy carries [its own repairs to GPUI](../native/desktop/vendor/README.md), among them those that Korean needs to be typed properly on Linux. But a whole desktop app stands on them, and Rust no longer needs Tauri to have a GUI. As of December 2026, yes, we are GUI.

## Why Rust

The screens, the core, and [Servo](https://servo.org/), the engine that shows web pages, are all written in Rust.

Korean developers have a word for people who treat Rust as a creed and will not rest until you have converted: _Reoseullam_ (러슬람), from "Rust" and "Islam". The joke is on the zealots, and they are still a nuisance. I am not one of them. If I were, the screens of the phone app would not be in Kotlin.

The reason is a **simpler toolchain**. With one language, one set of tools builds, checks and repairs everything, and an app does not have to drag a pile of odds and ends along with it.

## Why Servo

Blink and V8 are good technology. They also keep causing trouble.

- **Surprise installs:** in 2026 it was reported that Google Chrome [downloads a language model of more than 4 GB without asking](https://www.engadget.com/2166113/chrome-downloads-a-4gb-ai-file-without-user-consent-researcher-alleges/). Google answered that it has offered the feature since 2024 and that the settings can turn it off. That was Chrome and not Chromium, but Google leads both.
- **Security holes:** V8 had another one that was used in real attacks [in 2026](https://thehackernews.com/2026/09/google-releases-chrome-update-to-patch.html).
- **Memory:** Chrome has long been known for how much of it it eats.

Firefox has had a long struggle with memory leaks, and Mozilla once started a project named [MemShrink](https://blog.mozilla.org/nnethercote/2011/03/10/memshrink/) to bring its memory use down. It is still not as bad as Chrome, which helps itself first and asks later.

Servo is a new engine in Rust that aims to be [lightweight and fast](https://servo.org/about/). There are sites it cannot show properly yet, and Coy can open those with the Gecko engine. I hope it succeeds one day, and in style.
