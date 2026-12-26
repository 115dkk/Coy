function register(contract, create) {
  const registrar = Components.manager.QueryInterface(Ci.nsIComponentRegistrar);
  registrar.registerFactory(Services.uuid.generateUUID(), contract, contract, {
    QueryInterface: ChromeUtils.generateQI(['nsIFactory']),
    createInstance(iid) {
      return create().QueryInterface(iid);
    },
  });
}

function strings() {
  return Services.strings.createBundle('chrome://global/locale/dom/dom.properties');
}

// WindowGlobalParent asks about navigation in the parent process. HTMLInputElement
// asks about uploading a whole directory in the content process, after selection.
function installCollection() {
  register('@mozilla.org/embedcomp/prompt-collection;1', () => ({
    QueryInterface: ChromeUtils.generateQI(['nsIPromptCollection']),
    async asyncBeforeUnloadCheck(context) {
      const actor = context.currentWindowGlobal?.getActor('Prompt');
      if (!actor) return false;
      const message = strings().GetStringFromName('OnBeforeUnloadMessage2');
      const answer = await actor.ask('dialog', { kind: 'confirm', message, value: null });
      return answer?.accept === true;
    },
    confirmRepost() {
      return false;
    },
    confirmFolderUpload(context, name) {
      const message = strings().formatStringFromName('FolderUploadPrompt.message', [name]);
      return Services.prompt.confirmBC(context, Ci.nsIPromptService.MODAL_TYPE_CONTENT, null, message);
    },
  }));
}

let installed = false;
export class PromptChild extends JSWindowActorChild {
  actorCreated() {
    if (!installed && Services.appinfo.processType === Services.appinfo.PROCESS_TYPE_CONTENT) {
      installCollection();
      installed = true;
    }
  }

  handleEvent(event) {
    // A cached document can be hidden without destroying its actor.
    if (event.type === 'pagehide') this.sendAsyncMessage('Prompt:Hidden');
  }
}

const picker = Ci.nsIFilePicker;
const modes = [picker.modeOpen, picker.modeOpenMultiple, picker.modeGetFolder];

// FilePickerParent reads only file or files. Gecko makes the DOM objects in the
// remote process. Ignore initial directories and names supplied by the page.
class FilePicker {
  QueryInterface = ChromeUtils.generateQI(['nsIFilePicker']);
  kinds = new Set();
  selected = [];

  init(context, title, mode) {
    this.global = context.currentWindowGlobal;
    this.mode = mode;
  }

  async isModeSupported(mode) {
    return modes.includes(mode);
  }

  appendFilters() {}
  appendRawFilter() {}
  appendFilter(title, filter) {
    for (const item of filter.split(';')) {
      if (this.kinds.size >= 128) break;
      const match = /^\*\.([a-z0-9]{1,32})$/i.exec(item.trim());
      if (match) this.kinds.add(match[1].toLowerCase());
    }
  }

  get file() {
    return this.selected[0] ?? null;
  }

  get files() {
    const files = Cc['@mozilla.org/array;1'].createInstance(Ci.nsIMutableArray);
    for (const file of this.selected) files.appendElement(file);
    return files.enumerate();
  }

  open(callback) {
    this.pick().then(
      ok => callback.done(ok ? picker.returnOK : picker.returnCancel),
      () => callback.done(picker.returnCancel)
    );
  }

  async pick() {
    if (!modes.includes(this.mode) || !this.global?.isCurrentGlobal) return false;
    const multiple = this.mode === picker.modeOpenMultiple;
    const folder = this.mode === picker.modeGetFolder;
    const actor = this.global.getActor('Prompt');
    const answer = await actor.ask('files', { multiple, folder, kinds: [...this.kinds] });
    const paths = answer?.paths;
    if (!Array.isArray(paths) || !paths.length || (!multiple && paths.length !== 1)) return false;
    const selected = [];
    for (const path of paths) {
      if (typeof path !== 'string' || path.includes('\0') || !PathUtils.isAbsolute(path)) return false;
      const file = Cc['@mozilla.org/file/local;1'].createInstance(Ci.nsIFile);
      file.initWithPath(path);
      if (file.isSymlink() || !(folder ? file.isDirectory() : file.isFile())) return false;
      selected.push(file);
    }
    if (!this.global.isCurrentGlobal) return false;
    this.selected = selected;
    return true;
  }
}

function refuseAuth() {
  const refuse = () => false;
  return {
    QueryInterface: ChromeUtils.generateQI(['nsIAuthPrompt', 'nsIAuthPrompt2']),
    prompt: refuse,
    promptAuth: refuse,
    promptPassword: refuse,
    promptUsernameAndPassword: refuse,
    asyncPromptPassword: async () => false,
    asyncPromptUsernameAndPassword: async () => false,
    asyncPromptAuth(channel, callback, context) {
      function finish(userCancel) {
        const pending = callback;
        callback = null;
        pending?.onAuthCancelled(context, userCancel);
      }
      Services.tm.dispatchToMainThread(() => finish(true));
      return { QueryInterface: ChromeUtils.generateQI(['nsICancelable']), cancel: () => finish(false) };
    },
  };
}

export function installPickers() {
  ChromeUtils.registerProcessActor('ContentPrefs', {
    parent: { esModuleURI: 'resource://gre/modules/ContentPrefServiceParent.sys.mjs' },
    child: { esModuleURI: 'resource://gre/modules/ContentPrefServiceChild.sys.mjs' },
  });
  installCollection();
  register('@mozilla.org/filepicker;1', () => new FilePicker());
  register('@mozilla.org/content-permission/prompt;1', () => ({
    QueryInterface: ChromeUtils.generateQI(['nsIContentPermissionPrompt']),
    prompt: request => request.cancel(),
  }));
  register('@mozilla.org/passwordmanager/authpromptfactory;1', () => ({
    QueryInterface: ChromeUtils.generateQI(['nsIPromptFactory']),
    getPrompt: (window, iid) => refuseAuth().QueryInterface(iid),
  }));
  const cancel = launcher => launcher.cancel(Cr.NS_BINDING_ABORTED);
  register('@mozilla.org/helperapplauncherdialog;1', () => ({
    QueryInterface: ChromeUtils.generateQI(['nsIHelperAppLauncherDialog']),
    show: cancel,
    promptForSaveToFileAsync: cancel,
  }));
}
