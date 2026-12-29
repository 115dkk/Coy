// The sign-in of a site that the person takes over from their own Firefox (docs/adr/0057). What a cookie holds
// is said to nobody here, and not to the console either: an error is an answer without a count.
//
// An answer is given once Gecko's file of cookies says the same as its memory, for a thread of its own writes that
// file a moment later. An engine that is killed after the answer has kept what it was asked, and forgotten it.
import { Sqlite } from 'resource://gre/modules/Sqlite.sys.mjs';
import { setTimeout } from 'resource://gre/modules/Timer.sys.mjs';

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

function siteOf({ host }) {
  const name = host.replace(/^\./, '');
  try {
    return Services.eTLD.getBaseDomainFromHost(name);
  } catch {
    // An address, or a name without a dot.
    return name;
  }
}

const row = (host, path, name, value) => JSON.stringify([host, path, name, value]);

// The cookies of a site that last: those in memory, and those in the file.
function inMemory(site) {
  const all = Services.cookies.getCookiesFromHost(site, {}).filter(cookie => !cookie.isSession);
  return all.map(({ host, path, name, value }) => row(host, path, name, value));
}

async function onDisk(file, site) {
  const rows = await file.execute(
    `SELECT host, path, name, value FROM moz_cookies
     WHERE originAttributes = '' AND (host = :site OR substr(host, -length(:below)) = :below)`,
    { site, below: `.${site}` },
  );
  return rows.map(one => {
    const [host, path, name, value] = ['host', 'path', 'name', 'value'].map(column => one.getResultByName(column));
    return row(host, path, bytes(name), value);
  });
}

// Whether the file has all of it within three seconds.
async function written(sites) {
  const path = PathUtils.join(PathUtils.profileDir, 'cookies.sqlite');
  const file = await Sqlite.openConnection({ path, readOnly: true });
  const agrees = async site => {
    // Memory is asked last, for a page of the site may set another one at any time.
    const disk = await onDisk(file, site);
    return disk.sort().join() === inMemory(site).sort().join();
  };
  try {
    for (const site of sites) {
      for (let left = 60; !(await agrees(site)); left--) {
        if (!left) return false;
        await new Promise(resolve => setTimeout(resolve, 50));
      }
    }
    return true;
  } finally {
    await file.close();
  }
}

export class SignIns {
  #cookies = [];

  // How many of them Gecko has, once the last of them has come. A later one may have pushed an earlier one out.
  async put({ cookies, last }) {
    this.#cookies.push(...cookies);
    if (!last) return null;
    const all = this.#cookies;
    this.#cookies = [];
    const count = all.filter(add).filter(has).length;
    try {
      return (await written(new Set(all.map(siteOf)))) ? count : null;
    } catch {
      return null;
    }
  }

  async forget(site) {
    try {
      const { CLEAR_COOKIES_AND_SITE_DATA } = Ci.nsIClearDataService;
      const failed = await new Promise(resolve =>
        Services.clearData.deleteDataFromSite(site, {}, true, CLEAR_COOKIES_AND_SITE_DATA, resolve),
      );
      return !failed && (await written([site]));
    } catch {
      return false;
    }
  }
}
