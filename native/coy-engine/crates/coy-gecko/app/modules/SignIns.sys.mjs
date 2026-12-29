// The sign-in of a site that the person takes over from their own Firefox (docs/adr/0057). What a cookie holds
// is said to nobody here, and not to the console either: an error is an answer without a count.

const sameSites = {
  none: Ci.nsICookie.SAMESITE_NONE,
  lax: Ci.nsICookie.SAMESITE_LAX,
  strict: Ci.nsICookie.SAMESITE_STRICT,
};
// Gecko takes a value as text and a name as bytes (tried in ESR 153.9).
const bytes = text => Array.from(new TextEncoder().encode(text), byte => String.fromCharCode(byte)).join('');

function add({ host, path, name, value, expires, secure, httpOnly, sameSite }) {
  try {
    const { result } = Services.cookies.add(
      host,
      path,
      bytes(name),
      value,
      secure,
      httpOnly,
      false, // It lasts longer than this run.
      Services.cookies.maybeCapExpiry(expires),
      {},
      sameSites[sameSite] ?? Ci.nsICookie.SAMESITE_UNSET,
      Ci.nsICookie.SCHEME_HTTPS,
      false,
    );
    return result === Ci.nsICookieValidation.eOK;
  } catch {
    return false;
  }
}

function has({ host, path, name }) {
  try {
    return Services.cookies.cookieExists(host, path, bytes(name), {});
  } catch {
    return false;
  }
}

export class SignIns {
  #cookies = [];

  // Returns how many of them Gecko has, once the last of them has come. A later one may have pushed an earlier one out.
  put({ cookies, last }) {
    this.#cookies.push(...cookies);
    if (!last) return null;
    const all = this.#cookies;
    this.#cookies = [];
    const taken = all.filter(add);
    return taken.filter(has).length;
  }

  forget(site) {
    return new Promise(resolve => {
      const { CLEAR_COOKIES_AND_SITE_DATA } = Ci.nsIClearDataService;
      Services.clearData.deleteDataFromSite(site, {}, true, CLEAR_COOKIES_AND_SITE_DATA, failed => resolve(!failed));
    }).catch(() => false);
  }
}
