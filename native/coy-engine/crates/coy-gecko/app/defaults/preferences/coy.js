pref("toolkit.defaultChromeURI", "chrome://coy/content/start.xhtml");
pref("general.useragent.compatMode.firefox", true);
pref("intl.accept_languages", "en-US,en");
pref("layout.css.devPixelsPerPx", "1");

// Firefox's sandbox levels. With greprefs alone the two levels start at zero.
pref("security.sandbox.content.level", 6);
pref("security.sandbox.content.read_path_whitelist", "");
pref("security.sandbox.content.write_path_whitelist", "");
pref("security.sandbox.content.syscall_whitelist", "");
pref("security.sandbox.socket.process.level", 2);
pref("browser.tabs.remote.autostart", true);
pref("fission.autostart", true);
pref("fission.webContentIsolationStrategy", 1); // Separate all sites, not just those with sign-ins.

// Firefox sets these in its own application, not in Gecko's defaults.
pref("security.mixed_content.block_active_content", true); // No HTTP scripts in an HTTPS page.
pref("security.allow_parent_unrestricted_js_loads", false); // Only trusted scripts in the first process.
pref("dom.disable_open_during_load", true); // A new window needs a gesture.
pref("privacy.globalprivacycontrol.functionality.enabled", true); // Honour the person's privacy signal when set.
pref("privacy.globalprivacycontrol.pbmode.enabled", true); // Send it by default in private contexts.
pref("xpinstall.signatures.required", true); // Never accept unsigned extensions.
pref("xpinstall.enabled", false); // A page cannot install an extension.

// Until the program gives us a port, even startup requests must go nowhere.
pref("network.proxy.type", 1);
pref("network.proxy.http", "127.0.0.1");
pref("network.proxy.http_port", 1);
pref("network.proxy.ssl", "127.0.0.1");
pref("network.proxy.ssl_port", 1);
pref("network.proxy.no_proxies_on", "");
pref("network.proxy.allow_hijacking_localhost", true); // Also ask Coy about loopback.
pref("network.proxy.allow_bypass", false);
pref("network.proxy.failover_direct", false);
pref("network.dns.disabled", true); // Only the proxy looks up names.
pref("network.trr.mode", 5); // Not even DNS over HTTPS.
pref("network.dns.disablePrefetch", true);
pref("network.dns.disablePrefetchFromHTTPS", true);
pref("network.predictor.enabled", false);
pref("network.prefetch-next", false);
pref("network.http.speculative-parallel-limit", 0);
pref("network.http.max-connections", 400); // Leave the proxy room for the scripts and connections still closing.
pref("network.http.http3.enable", false); // The proxy carries TCP alone.
pref("network.webtransport.enabled", false);
pref("media.peerconnection.enabled", false); // No direct media sockets.

// Standard protection and partitioned storage, with no list downloads.
pref("network.cookie.cookieBehavior", 5);
pref("network.cookie.cookieBehavior.pbmode", 5);
pref("privacy.trackingprotection.harmfuladdon.enabled", true);
pref("privacy.trackingprotection.fingerprinting.enabled", true);
pref("privacy.trackingprotection.cryptomining.enabled", true);
pref("browser.safebrowsing.malware.enabled", false);
pref("browser.safebrowsing.phishing.enabled", false);
pref("browser.safebrowsing.blockedURIs.enabled", false);
pref("browser.safebrowsing.downloads.enabled", false);
pref("browser.safebrowsing.downloads.remote.enabled", false);
pref("browser.safebrowsing.realTime.enabled", false);

// The engine never checks in. Coy supplies the next version.
pref("toolkit.telemetry.enabled", false);
pref("datareporting.policy.dataSubmissionEnabled", false);
pref("network.captive-portal-service.enabled", false);
pref("network.connectivity-service.enabled", false);
pref("app.normandy.enabled", false);
pref("app.update.auto", false);
pref("services.settings.poll_interval", 0);
pref("extensions.update.enabled", false);
pref("extensions.systemAddon.update.enabled", false);
pref("dom.push.enabled", false);
pref("media.gmp-manager.updateEnabled", false);
pref("media.eme.enabled", false); // Play ordinary media, never install a CDM.
pref("media.autoplay.default", 1); // Sound needs a gesture.
pref("webgl.disabled", true); // Headless, with no graphics card.
pref("dom.webgpu.enabled", false);

// A page has no window of its own, no devices and no system handlers.
pref("dom.disable_window_flip", true);
pref("dom.disable_window_move_resize", true);
pref("browser.link.open_newwindow", 3);
pref("browser.link.open_newwindow.restriction", 0);
pref("network.protocol-handler.external-default", false);
pref("network.protocol-handler.external.mailto", false);
pref("geo.enabled", false);
pref("permissions.default.camera", 2);
pref("permissions.default.microphone", 2);
pref("dom.webnotifications.enabled", false);
pref("print.enabled", false);
pref("full-screen-api.enabled", false);
pref("dom.media-pip.enabled", false);
pref("media.videocontrols.picture-in-picture.enabled", false);
pref("general.autoScroll", false); // The middle button belongs to links.
pref("middlemouse.paste", false);
