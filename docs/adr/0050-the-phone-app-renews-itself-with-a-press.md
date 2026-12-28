---
status: accepted (2026-12-28)
---

# The phone app renews itself with a press

The app comes as a file of a release, and until now each newer one had to be fetched by hand from GitHub's page, opened and installed. The owner asked for what other apps outside a store do: an action within the app, and no visit to the page.

## Decisions

1. **The app asks GitHub by itself, and fetches nothing by itself.** It asks when it is opened, once a day at most, and marks the settings button when there is a newer version. The download begins with a press, for it can cost money on a mobile connection. The asking can be switched off.
2. **The rule for which version is offered is the desktop's** (`coy-release`): a release that is a try is offered to those who have one, and a stable one to everybody. It has to hold an app.
3. **Android installs, and Coy checks before.** The file has to have the size and the SHA-256 that GitHub names, the app's own name, a higher number, and the signer of the app that is installed. Some phones may name no signer for a file that is not installed yet; Android then is the one that finds out, for it replaces no app with one of another signer. No signer is written into the source: the installed app is the measure. The desktop's proof by Sigstore is not carried over. It would bring a verifier into the app, and Android's own rule already ties each version to the key of the one before.
4. **Android asks once for the leave to install apps**, on a page of its settings. The app says so beforehand, leads there, and goes on when the person is back. For the installation itself Android need not ask an app that replaces itself; where it does, its question is shown.
5. **What the person has written is saved before the app is handed over.** Android ends the app to replace it and does not start it again, so a notification says that it is done and leads back in.
6. **An app that was built by hand offers nothing.** A debug build takes another list of releases when it is told one over `adb`. That is how the phone lab has an app renew itself in an emulator with each pull request that touches the phone.

## Consequences

The app now speaks to GitHub (`api.github.com`, and the servers that hold its files) besides the computers it is paired with. The first version that can be fetched this way is the one after 0.15.0, which has to be installed by hand once more.

From 2027 on, Android wants the developers of apps outside a store to be registered, on phones with Google's services. The owner has to do that for the key that signs Coy.
