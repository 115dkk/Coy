# Share one browser tab with Coy

Open the add-on on the tab you want to share. Choose **Share this tab**, then accept it in Coy, over the session that is open there. The offer tells Coy the address and title. Once you accept, Coy can read the page, scroll, click a control it has seen and fill a text field. It does not get your history or access to other tabs, including tabs the page opens.

Choose **Cancel** before you have accepted it, or **Stop sharing** afterwards. You can also stop in Coy. Closing the tab, leaving its origin (scheme, host or port), losing access or losing the connection ends the share. Reconnecting does not bring it back.

Chrome and Edge grant access to the current tab when you open the add-on. The address, page content and activity go to the native host `dev.dkk115.coy` on this computer.

Your keys and pointer take priority. The add-on does not send real keystrokes, run agent scripts, take screenshots, read across origins, choose files or answer dialogs. A site can tell that a click came from a script. Do those steps yourself if the site needs a real press. A text box that you have written in keeps the agent from following a link out of the page or resetting the form. What it sends waits for you in Coy. The add-on cannot tell what you have written in a rich editor before you shared the tab, or foresee where a site's own scripts go.

## Firefox

You can also start in Coy. Answer once in Coy, on the computer or on your phone. You need not press the add-on. Coy can use the tab in front or open a new tab in the background. In a tab it opens, it can go to other addresses of the same origin. When it finishes, it closes only its own tab and leaves it open if you are using it or have used it in the last minute.

Firefox asks for access to websites when you install the add-on. If you take that permission away in `about:addons`, you can still share from the button and grant access to that site. The add-on checks the port as well as the scheme and host.

Coy can start a closed Firefox only with the signed add-on installed. Firefox removes a temporary, unsigned add-on when you restart it.

## Allow a site for good (Chrome and Edge)

Tick the box under the site's name before you share the tab. The browser then asks whether the add-on may use this site. After you accept the offer in Coy, its agents can open addresses of this site by themselves, also while the browser is closed. Coy starts the browser with one small window for that address, and the add-on closes the window when the agent is done with it. What the agent sends there still waits for you in Coy. Remove a site in Coy's settings, or take its permission away in the browser.

For this the add-on looks at windows of the kind that Coy opens (app windows with one tab). At a site that you have not allowed it can see that there is such a window, and not its address. The `idle` permission tells it whether somebody is at the computer, so that it does not close a window that you are using.

## Build and load by hand

Run from the repository root with Node 22 or newer. Choose an empty output directory:

```sh
node scripts/browser-extension/pack.mjs --out ./dist/browser-extension --zip
```

The packer includes the shared page agent, takes the version from the root `package.json` (or `--version`) and writes `chrome/`, `firefox/`, `chrome.zip` and `firefox.zip`. Load a generated folder, not `src/`.

- **Chrome 123 or later:** open `chrome://extensions`, enable Developer mode, choose **Load unpacked** and select `dist/browser-extension/chrome`.
- **Edge 123 or later:** open `edge://extensions`, enable Developer mode, choose **Load unpacked** and select the same `chrome` folder.
- **Firefox desktop 140 or later:** open `about:debugging#/runtime/this-firefox`, choose **Load Temporary Add-on** and select `dist/browser-extension/firefox/manifest.json`. This installation lasts until Firefox restarts.

Open Coy and switch on the browser you use so Coy registers the native host. Reload the add-on after rebuilding it. The ZIP files are unsigned.

## Tests and trials

```sh
node --test scripts/browser-extension/background.test.mjs
node --import tsx --test native/page-agent/page-agent.test.mjs
xvfb-run -a node scripts/browser-extension/try.mjs --browser chromium
xvfb-run -a node scripts/browser-extension/try.mjs --browser firefox --firefox /path/to/firefox
xvfb-run -a node scripts/browser-extension/check.mjs --bundle /path/to/a/packed/Coy --browser chromium --program /usr/bin/chromium
```

The Linux trials need Xvfb, `xauth` and `xdotool`. Use a fresh X screen: the trial sends keys to the focused window. The Chromium trial uses Playwright and its Chromium installation. The Firefox trial uses Marionette directly. Omit `--firefox` to use `firefox` on `PATH`.

Each trial packs into a temporary profile and adds a shortcut to open the actual popup. A Node program in the profile stands in for Coy. It exchanges native messages with the add-on and checks replies against a local test page. The trial closes the browser and removes the profile when it finishes. No running Coy or personal browser profile is needed. `check.mjs` takes a packed Coy in place of the stand-in, and an agent whose model is a list of steps.
