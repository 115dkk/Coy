# Use Coy from an Android phone

A phone connects directly to the copy of Coy running on your PC. You can pick up a conversation, start a task and answer an approval away from the keyboard. The PC does the work. It must be awake, with Coy running, on a network the phone can reach.

You need the Android app, for Android 12 and newer, and a desktop build with **Settings → Phone**. The app is the file `coy-phone-<version>.apk` of a [release](https://github.com/115dkk/Coy/releases). Download it on the phone and allow your browser to install apps when Android asks. After that the app [updates itself](#update-the-app). The core download alone cannot show a pairing code. If your build has no Phone page, it cannot pair yet.

**Pair only a phone you trust with the whole PC.** The connection allows nearly everything Coy does, including running terminal commands, reading and changing files and approving actions. The app may show fewer controls than the connection allows. A paired phone is not a read-only viewer.

## Connect for the first time

1. Put the phone and PC on the same trusted home network. A wired PC is fine. Guest Wi-Fi often keeps devices apart. If the two have no network in common, use [a USB cable](#over-a-usb-cable).
2. On the PC, open **Settings → Phone** and choose to connect a phone. On Windows the page opens Coy's port first, before the QR code. If Windows asks about the firewall, allow Coy on your private network, then press **Continue** on the page. You do not need to allow public networks. If Windows does not ask, just continue.
3. Coy covers all monitors. On Windows it switches to a separate desktop. If you did not ask to connect a phone, press **Esc** to return. Otherwise continue to the QR code. Do not send anyone a picture of it or share your screen while pairing.
4. Scan the code with Coy on the phone. It lasts two minutes. If the PC changes addresses before a phone uses the code, Coy shows a new one. Scan the new code. If it expires, ask for a new one on the PC.
5. The phone shows six digits. Type them **on the PC**, with the keyboard or the keypad on the screen, and press **Connect**. The PC does not show them, and after three wrong tries the pairing ends. If your phone shows no digits, somebody else's may have used the code: press **Cancel**. A phone name alone proves nothing.

If Windows locks during pairing, unlock it as usual. If pairing has ended, the running core returns you to your usual desktop.

Pairing turns on phone access. Return to your usual desktop. You can close the desktop window: while access is on and a phone is paired, the core stays up. If you quit the core or restart the PC, start Coy again. Turning access off disconnects all phones but keeps the list for next time.

## Over a USB cable

For a phone and a PC that share no network: a PC in a network that keeps its devices apart, a phone on mobile data, no Wi-Fi at all. The phone makes a network of its own over the cable, and the whole connection goes through it.

1. Plug the phone into the PC with a cable that carries data. Some only charge.
2. Turn on **USB tethering** on the phone. **Connect with a USB cable** in the app opens the page for it. The switch can be used only while the cable is in.
3. On the PC, start connecting a phone as above. If the PC is in no network, the QR code appears as soon as the phone is connected. Otherwise a code that is shown is made anew with the new address. Scan it.

Where the PC can tell that it is the phone at the cable that answers, it lets it in without the six digits. Otherwise it asks for them.

Afterwards the phone finds the PC over the cable by itself each time tethering is on, whatever address the PC gets. The same works the other way round without a cable: turn on the phone's hotspot and connect the PC to it.

While tethering is on, Windows may use the phone for the internet as well, and so its mobile data. Turn tethering off when you no longer need it. Windows 10 has no driver for the newer kind of tethering (NCM), which Pixel phones use since the Pixel 6. A VPN on the phone that takes all traffic can keep the app from reaching the PC.

This has yet to be tried with real phones. Tell us if yours does not get through.

## From another network

Pair at home first. To use mobile data or another Wi-Fi network, leave the phone connected to Coy and turn on **Connect from other networks** in **Settings → Phone** on the PC. This lets the Internet reach Coy's port. The switch is there once a phone is paired and **Let phones connect** is on. Only a phone that has already paired can get in. A new phone still has to pair at home.

How the way is opened stands under **Connection details** on the same page:

- **Automatic** asks the router to forward a TCP port. Coy renews the mapping while it is in use and asks the router to remove it when you turn access off.
- **Port forwarding** is for a port you have already forwarded to Coy's port on the PC. Enter the outside port. Coy asks a public STUN server for your public IPv4 address. You remove the forwarding rule yourself.
- **Fixed address** is for an address you know, such as `home.iptime.org:22690`. Include the outside port. A name that follows your router's address helps when the address changes. The phone looks it up each time it connects. You still need a way through the router.

Wait for the address to appear. Then turn off Wi-Fi on the phone and try over mobile data. An open port alone does not tell you that the phone can get through. The time of the last connection from outside tells you when a paired phone actually got in.

If another router stands in front of yours, you may need to forward a port on both and choose **Port forwarding**. If your provider shares a public address among customers, try a VPN such as Tailscale on both devices instead. With that VPN you can leave access from other networks off. A global IPv6 address can also work if the firewall lets the phone through.

The phone learns new addresses while connected. If the PC's address changes while you are away, you may have to connect at home again. Turning off access from other networks leaves home connections alone. It also goes off when you remove the last phone in **Settings → Phone**.

## Choose the model

Tap the field for a new task or for a message. The model and its reasoning effort stand under it. Tap them to see the models of the provider in use, go back for the other providers, and pick a model and then its effort.

What you pick for a new task also holds for the next ones on that PC. **Default model** goes back to what the PC would take itself. In a conversation the change counts from the next message.

The switch for ultracode is in the same place. For a new task it holds for that one alone.

A run of ultracode has a line over the field, with how many of its agents are done and a button that stops it.

## Name a file or a skill

Type **@** and a part of a name to pick a file of the project on the PC, or **$** to pick a skill. Both are also under **+**, for keyboards that have these signs on another page. The files are those of the folder you work in; without a project there are none.

## Find, rename and archive a conversation

The glass at the top of the list leads to the search. It finds titles with every letter you type, on all PCs that are connected. **Search in what was said** looks through the conversations themselves and shows the best passage of each. While nothing is typed, the page lists what is archived. Tap an archived conversation to bring it back and open it.

Press long on a conversation in the list, or open the menu at its top, to give it another name or to archive it. You can archive one in which nothing goes on. **Undo** brings it back while the line for it is there.

## See what has changed in files

At the end of a turn that changed files a line says how many. Tap it to see them, and tap a file to see its lines. **Undo** takes back what the turn did to files on the PC, and **Reapply** does it again. A file that has changed since then is left as it is, and the page says so. While a turn is at work, neither can be pressed.

**Changes** in the menu at the top of a conversation shows everything that has changed in its project since the last commit, whoever changed it.

## Go back to a message

Tap a message of your own to see what can be done with it. **Edit message** takes the conversation back to the point before it and puts its text into the field, together with its pictures and small files. First you see which files have changed since then, and choose whether they go back too or only the conversation. What a command did outside the project folder and what was committed to Git stays.

**Continue in a new task from here** leaves the conversation as it is and opens a new one with everything before the message. The same icon at the end of an answer, beside the one that copies it, opens a new one with everything up to there, and its field is empty. While a turn is at work, none of them can be pressed.

## Commands

Write `/` in the message field, and a list shows the commands: `/compact` shortens the conversation, `/model` and `/effort` open the choice of the model, `/goal` sets a goal, `/new` begins a task, `/clear` empties the model's context, and others open a page of the PC's settings. They have the names of the desktop. Tap one to run it, or write it whole and send it. `/clear` runs only when it is sent: a tap writes it into the field. What was said stays, a line shows where the context was cleared, and your next message names the conversation anew unless you had named it. A mistyped command stays in the field, and a line says that Coy does not know it: the agent never gets it as a message. The commands of your plugins stand in the same list. They go to the agent, with what you write behind them.

`$` lists the skills and `@` the files of the project. A command or skill that Coy knows has its own colour in the field, and a skill keeps it in the message that you sent.

Bold, italics, struck out words and code have their form while you write them in Markdown. Their signs, such as `**`, are only seen while the cursor is beside them. The agent gets the text with every sign. Coy leaves a star alone where no word begins, as in `src/*.rs`, and never takes an underscore for a sign.

## Set a goal

**Set a goal** in the menu at the top of a conversation has the agent work turn after turn until it says that the goal is reached, or cannot be. You can set a time limit. The goal stands over the field with how far it is. Tap it to pause it, change it or end it.

## Ask about a task while it goes on

The two bubbles at the top of a conversation open its **side chat**. Where the screen has no room for them, **Side chat** is the first entry of the menu. A small model that has read the record of the task answers there: why the agent looked at a file, or how far it is. The agent does not see it, and its work goes on. You can also write `/btw` or `/side` in the message field, with your question behind it. The side chat takes no files.

The line under the title says what the agent does meanwhile. When it waits for you, the line says so. Tap it to see the request.

**Put into the message** adds an answer to the message you are writing to the agent and takes you there. Nothing is sent until you send it.

In the menu you choose the model that answers. The choice holds for every side chat on that PC. Coy chooses one if you do not. **Clear** deletes all questions and answers of this side chat. When the next question sends a lot, a line over the field says about how many tokens.

The side chat is the same one that the PC shows beside the conversation. If the PC's version of Coy does not have it yet, the app says so when you first open it.

## Files from an agent

Ask for a file in a conversation, for example "send me the APK when it is built". The agent offers it to your phone with the tool `send_to_phone`, and the phone fetches it as it fetches a file you send from the PC. If the phone is off, the file waits. If you paired several phones, say which one you mean.

An agent cannot send a file that it may not read. Before a file goes that can hold passwords or keys, such as `.env` or a private key, Coy asks you each time. A folder has to be packed into an archive first, and Coy does not look into archives.

The conversation has a card for the files. On the phone they are for, it shows how far each one is, asks before using mobile data and opens a file once it is there. On another phone it only names them.

## Change the PC's settings

Open the app's settings, choose the PC and tap **Settings of this computer**. You can change most of what the PC's own window offers: the context and the prompt cache, instructions, agents and their models, ultracode, auto mode, allowed and forbidden commands, MCP servers, skills, plugins, [hooks](#switch-hooks-off), notifications, storage and the general page. A change is saved on the PC at once and counts there as if you had made it in the window.

If something was edited on the PC while you had it open on the phone, Coy keeps the PC's version and says so. Lists such as the allowed commands keep entries that were added on the PC meanwhile.

These stay on the PC: which phones may connect, signing in to a provider, adding a plugin from a folder, and the look of the window. The PC needs the same version of Coy as the app or a newer one.

## Switch hooks off

[Hooks](hooks.md) are programs that run on the PC by themselves at certain moments, such as before a tool runs. If one of them refuses what the agent does, or costs a call to a model each time, you can stop it from the phone. Open **Settings of this computer** and tap **Hooks**. The first switch is for all of them. Below it stand your own hooks, those of each plugin and those of a project. Tap a hook to see the whole line that runs. A change counts from the next event on, even in an open conversation. The agent's setup tool cannot change these switches.

The page begins with the project of the conversation that you were in during the last hour. Tap its name to choose another. A switch in grey is on, but the hook does not run: its folder waits for your answer, for example, or it is for another operating system.

When a folder has hooks that nobody has answered for, a card over the message field asks whether to run them, in a conversation and in a new task. You can write and send without answering. Until you answer, the hooks of that folder do not run. The answer holds for the PC as well. To change it, choose the project on the page **Hooks**.

## Update the app

When you open the app, it asks GitHub once a day whether there is a newer version. If there is one, the settings button has a dot, and the version stands at the top of the settings with its size and **What is new**. Nothing is downloaded until you tap **Update**. A download that breaks off goes on where it stopped.

The first time, Android wants you to allow Coy to install apps. The app leads you to that page of the phone's settings, and the update goes on when you come back. While Android installs the new version, Coy closes. Tap the notification, or open Coy again. Your computers, conversations and drafts are still there.

**About** in the settings has a line to check at once and the switch for the daily check. An app with another signature than the releases, such as one you built yourself, cannot be updated this way. Versions before 0.15.0 cannot do it either: get a newer one from the [releases](https://github.com/115dkk/Coy/releases) once.

## See what is left of your plan

The ring at the top of a conversation shows how full the model's context is. Tap it to see the limits of the plan the conversation runs on, how much of each is left and when it resets, and your credits. With an API key it shows the balance, if the provider reports one. A dot on the ring means that a limit for this model has 10 % or less left. For a model that runs on the PC there is only the context.

**Compact context** in the same place puts a summary in place of what was said so far. While the agent works, that happens at the end of its turn.

You can also choose another context size for the conversation. If the conversation does not fit into it, Coy says so first and asks again.

The same place says how long the provider still holds the conversation in its prompt cache, what Coy does before the cache ends, and what your next message does once it is gone. A button stops what comes next. In the settings you choose whether Coy refreshes the cache, compacts the conversation or has the model tidy its context, also for a cache that is not refreshed any more. After a compaction the size of the context is an estimate until the next answer, and the first part of the request, with the tools and the instructions, stays in the cache for a while. In a long conversation, a line over the message field tells you when the cache is gone, since your next message may then cost more than usual.

## If a phone is lost

On the PC, open **Settings → Phone**, find the phone and remove it. If you cannot tell which phone it is, turn off access first. Removing a phone disconnects it and rejects its key. It cannot reconnect unless you pair it again. Coy drops requests that are still waiting. Removal does not erase what the phone has already seen or undo work it started.

Turning access off disconnects phones even if Coy cannot save the setting. Coy retries the write. If you restart before it succeeds, access may be on again.

If Coy cannot save a removal, it tries to move the old list aside. In that case no phone can connect after a restart until Coy saves the remaining list or you pair again. If Coy cannot move the list either, **the removed phone could come back after a restart**. Keep access off, fix the storage problem and retry the removal. Check the list before turning access back on. If you cannot save the settings either, keep the PC off the network until you can verify the removal.

## If the phone cannot connect

- Check that the PC is awake and access is on. Try the same home network first. If none of the addresses the phone remembers still works, pair again.
- Coy listens on **TCP 22690** unless you change the port in **Settings → Phone**. If another program uses it, choose a free port from 1024 through 65535. The listener opens for pairing even when access is off. You do not need a router port forward at home.
- On Windows, **Settings → Phone** says when the firewall keeps phones out, and has buttons that open the right settings. An installed Coy listens with `coy-port.exe` in the folder that Coy is installed in. Allow it on your private network once, and later versions keep that ([ADR 0051](adr/0051-the-phones-port-has-a-program-that-stays-where-it-is.md)). If you unpacked Coy by hand, allow `core\coyd.exe` from the folder you actually use. Windows asks again when you unpack a new version in a different folder. An allowed port does not guarantee a route from your phone. On Linux, check the firewall for the same TCP port on your home network.
- If Coy cannot open its secret store, unlock it. If the PC's key is missing or has changed, restore the original key or remove all the old pairings and pair again.

## What stays on the PC

Your projects, session history and model settings stay on the PC. The phone receives what it asks to see, including conversation text and tool output. Coy does not pass the connection through a server run by its developers. The PC still sends requests to the model providers you configured.

The PC keeps its private key in its secret store. Under its data folder, `reach/phones.json` holds a digest of the PC's public key and the phones' public keys, names and models. It records when each phone paired, when it was last seen and when it last came in from outside. The switches, port and choice of how to connect are in `reach/settings.json`. The phone keeps its own key and remembers how to reach the PC. The QR code and comparison digits do not go into your conversation.

For pairing and while access from other networks is off, Coy accepts loopback, private, shared (100.64.0.0/10), link-local and IPv6 unique-local addresses, plus addresses on a network of the PC itself (IPv4 by its mask, IPv6 by its prefix with at least 64 matching bits).
