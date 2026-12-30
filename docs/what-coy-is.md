# What Coy is

**English** | [한국어](what-coy-is.ko.md)

Coy is a tool for using AI. The AI works on your computer with its files, its commands and its browser. I put the most work into making it good at writing code, but code is only one of the uses. I always keep one session around as an odd-job man for whatever comes up, and you are welcome to use Coy like that.

What it can do is in the [README](../README.md). This page is about why it is made the way it is.

## Make it yours

If Coy has a banner, the word on it is **custom**. Run it as it comes, or set it up first. Both are fine.

You decide on the model and how hard it thinks, on instructions that differ from model to model, on the plugins each agent gets, on hooks, on the commands that run without asking, on the rules of auto mode, and on the fonts. The instructions Coy ships with are there to be read and changed as well.

## Free code

Another word for that is freedom. Free in the sense the Free Software Foundation means, not as in free beer.

I do not agree with the FSF on what follows from it, though. The FSF recommends copyleft: if you pass on a modified version, the people you give it to get the same freedoms you did. I believe code is free when people can do what they like with it, and that includes taking it, building a closed product on it and leaving without a word of thanks. So Coy is under [Apache-2.0](../LICENSE), which allows all of that. If you pass the code on, section 4 of the licence says what has to go with it.

If you find Coy under the GPL one day, it is because it needed code that is under the GPL ([ADR 0005](adr/0005-gpl-switch-when-zed-code-lands.md)). A necessity, not a change of heart. Even then I have no plans to play licence cop. The terms still apply, though, and I cannot speak for the other copyright holders. Good luck, and may nobody pick a fight with you.

## Free from the latest hardware

Coy has to run on a lousy computer too.

An Electron app ships with its own copy of Chromium. Somebody wants to use one app, and you make their computer run another Chrome for it. I think that is wicked. It is why I put up with Tauri in earlier projects, since it at least does not ship a Chromium. But the WebView2 it uses on Windows [is based on Chromium as well](https://v2.tauri.app/reference/webview-versions/), and it has the appetite for memory to go with it.

So Coy's desktop app is a native one, without a browser under its screens.

There is still some way to go. On Linux you need a Vulkan driver, and a heavy web page takes a lot of memory in Coy too. The web engine shuts down when no page needs it.

## Are we GUI yet?

Say that you are writing a GUI in Rust and somebody will ask whether we are GUI yet. The joke has [a website of its own](https://areweguiyet.com/).

It was a joke with a point. All through 2025, and still in early 2026 when I started a whole string of Tauri projects, every Rust GUI library I looked at was either crude or not finished. [An April 2025 survey](https://www.boringcactus.com/2025/04/13/2025-survey-of-rust-gui-libraries.html) went through 43 of them and said of [GPUI](https://gpui.rs/), the one Coy uses today: "I'm not sure you're actually supposed to use GPUI at this stage." Tauri was the sensible choice then.

By December 2026 things had changed. [GPUI 0.3](https://crates.io/crates/gpui/versions) came out on 9 December and [GPUI Kit 1.0](https://crates.io/crates/gpui-kit/versions), the library of components on top of it, on 14 December. On 20 December I settled on them for Coy. They are not flawless: Coy carries [its own fixes to GPUI](../native/desktop/vendor/README.md), including some for typing Korean properly on Linux. But a whole desktop app stands on them, and I no longer need Tauri to build one in Rust. As of December 2026, yes, we are GUI.

## Why Rust

The desktop UI, the core, and [Servo](https://servo.org/), the engine that shows web pages, are all written in Rust.

Some Korean developers have a name for Rust zealots: **Rusllam** (러슬람), from "Rust" and "Islam". You know the type. You ask how to centre a button in Kotlin, and they tell you to rewrite the app in Rust. They are still a nuisance, and I am not one of them. If I were, the screens of the phone app would not be in Kotlin.

The reason is a **simpler toolchain**. The same tools build, check and fix the desktop UI, the core and the web engine, and the app does not have to drag a pile of odds and ends along with it.

## Why Servo

Blink and V8 are good technology. They also keep causing trouble.

- **Surprise installs:** in 2026 it was reported that Google Chrome [downloads a language model of more than 4 GB without asking](https://www.engadget.com/2166113/chrome-downloads-a-4gb-ai-file-without-user-consent-researcher-alleges/). Google answered that it has offered the feature since 2024 and that you can turn it off in the settings. That was Chrome and not Chromium, but Google leads both.
- **Security holes:** V8 had another one that was used in real attacks [in 2026](https://thehackernews.com/2026/09/google-releases-chrome-update-to-patch.html).
- **Memory:** Chrome has long been known for its appetite.

Firefox has had its own trouble with leaking memory, and Mozilla even started a project called [MemShrink](https://blog.mozilla.org/nnethercote/2011/03/10/memshrink/) to bring its memory use down. I still find it better than Chrome, which helps itself first and asks later.

Servo is an engine written from scratch in Rust that aims to be [lightweight and fast](https://servo.org/about/). There are sites it cannot show properly yet, and Coy can open those with the Gecko engine. I hope Servo makes it one day, and in style.
