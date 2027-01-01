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

## Free from servers

Why should two devices of mine have to go through somebody else's server to talk to each other? I have never understood that. The first thing I made out of that question was the [UAC Remote Controller](https://github.com/115dkk/Windows_UAC_Remote_Controller), which lets you approve a Windows administrator prompt from an Android phone. The way a phone connects to Coy began as code from that program, and grew from there.

The phone connects straight to the computer: over the same network or a USB cable at home, and through a port of your router when you are out. Where the provider puts many homes behind one address, that does not work, and you need a VPN such as Tailscale. And the AI models still run on the servers of whoever made them. That much is out of my hands.

Above all, servers cost money. If I had to keep a service running out of my own pocket, that would one day be the reason it starts to charge you, or shuts down. Or, to be honest, **I am broke.** Happy now?

The UAC Remote Controller is under the GPL. It approves administrator rights, and I do not want anybody to turn it into something you cannot trust and pass it on with the source hidden. The part that connects two devices over a network needs no such defence, so the crates that came into Coy are [relicensed under Apache-2.0](adr/0004-uac-crates-relicensed-to-apache-for-coy.md). The code in the original repository is still under the GPL. If you need code that connects devices directly, take [the one in Coy](../native/core/crates/mixdog-reach-way).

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

## Why Coy brings a shell to Windows

An AI that works on a computer needs a shell. Linux has Bash. Windows has three to choose from, and I trust none of them.

- **Git Bash** is [a Bash emulation for running Git from the command line](https://gitforwindows.org/). It is the duct tape that keeps Git going there, and in my experience it is a heap of bugs.
- **PowerShell** is the Java of shells. It takes a lot of words to say anything, and Windows [does not let it run scripts](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_execution_policies) until you change a setting. I suspect that even Microsoft never expected it to be used this much.
- **cmd** is decades old. Back in 2017 Microsoft already wrote that it had [got to the point](https://devblogs.microsoft.com/commandline/rumors-of-cmds-death-have-been-greatly-exaggerated/) where it could no longer be improved easily.

I once wrote a PowerShell script to use Claude Code remotely. The file to double-click still had to be a cmd one:

```bat
@echo off
pwsh -NoExit -NoProfile -ExecutionPolicy Bypass -File "%~dp0bridge.ps1"
```

**So at the very bottom it is cmd, decades old, that gets PowerShell out of bed.** That is how far you can rely on PowerShell.

Claude Code and Codex lean on these shells as they are. Where something needs Bash they take Git Bash, **just because**, and PowerShell for everything else. Claude Code takes [Git Bash if it is installed and PowerShell if not](https://code.claude.com/docs/en/setup), and Codex takes [PowerShell](https://learn.chatgpt.com/docs/windows/windows-app). Neither shell can be relied on, and neither is theirs. So they get to pray, every single day, that nothing goes wrong.

I did not feel like praying, so I went looking for something Bash-like. I have that word from GRUB. The day Ubuntu would not start on my computer, the screen that came up instead told me that "Minimal BASH-like line editing is supported." At the time I thought it was mocking me. Here it turned out to be a very useful idea. Bash-like is enough, and nobody has to drag the real Bash to Windows.

So Coy comes with [unabashed](https://github.com/skeeto/unabashed), an open source shell, and with grep, sed, awk, jq and other tools ([ADR 0054](adr/0054-coy-brings-its-own-shell-on-windows.md)). This is what I like about it.

- **The AI gets far fewer commands wrong.** To me it feels exponential, as if the model had become smarter. It has not. It just walks into fewer walls, but if you are the one who has to watch, that counts as recovery.
- **The tools are old and powerful.** They are terse, they were made to work together in a pipe, and they replace the long-winded syntax of PowerShell. The commands an AI writes are still long, because it does a great deal in one go. A long command made of short tools simply means that a lot of work got done.
- **You do not need Git to have a shell.** Developers sometimes assume that every computer has their tools installed. Anyone who has tried to hand a Python program to somebody else knows how that ends.
- **When something breaks, Coy can fix it.** Bash, awk and jq are built from source. That is how awk and jq stopped writing Windows line endings. No prayers to the maintainers of Git are needed.
- **Hooks written for Bash work.** Most hooks in plugins for Claude Code are written for it, and Coy runs them in this shell on Windows too. A hook that needs a tool the shell does not have yet will still fail, and I am filling those gaps.
- **It is the same shell on every Windows.** It comes with Coy, so no computer has another version of it or lacks one of the tools.

Agents on Windows use this shell by default now. If you need PowerShell, you can choose it in the settings.

An AI that moves about on Windows as **freely** as it does on Linux would be quite something.
