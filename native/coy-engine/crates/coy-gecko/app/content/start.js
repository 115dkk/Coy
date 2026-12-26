'use strict';

window.addEventListener('load', () => {
  try {
    // The Windows launcher lends the first thread its rights just for startup.
    if (Services.appinfo.OS === 'WINNT') {
      // ESR uses level 9 on Windows, rather than Linux's level 6.
      Services.prefs.getDefaultBranch('').setIntPref('security.sandbox.content.level', 9);
      const { ctypes } = ChromeUtils.importESModule('resource://gre/modules/ctypes.sys.mjs');
      const dll = ctypes.open('advapi32.dll');
      const reverted = dll.declare('RevertToSelf', ctypes.winapi_abi, ctypes.int)();
      dll.close();
      if (!reverted) throw new Error('Could not drop startup rights');
    }
    ChromeUtils.importESModule('resource://coy/modules/Link.sys.mjs').start(window);
  } catch (error) {
    console.error(error);
    Services.startup.quit(Ci.nsIAppStartup.eForceQuit);
  }
}, { once: true });
