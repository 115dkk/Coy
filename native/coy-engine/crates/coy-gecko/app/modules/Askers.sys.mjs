// The desktop may open a window elsewhere or not at all. Keep the order even when two pages ask for the same address.
export class Askers {
  requests = [];

  constructor(win) {
    this.win = win;
  }

  add(page, url, asker) {
    const now = this.win.performance.now();
    this.expire(now);
    if (this.requests.filter(request => request.page === page).length >= 32) return false;
    this.requests.push({ page, url, asker, until: now + 60000 });
    this.schedule(now);
    return true;
  }

  take(url) {
    this.expire(this.win.performance.now());
    const index = this.requests.findIndex(request => request.url === url);
    if (index >= 0) return this.requests.splice(index, 1)[0].asker;
  }

  forget(page) {
    this.requests = this.requests.filter(request => request.page !== page);
  }

  expire(now) {
    while (this.requests[0]?.until <= now) this.requests.shift();
  }

  // Release the principals even if no other window opens.
  schedule(now) {
    if (this.timer || !this.requests.length) return;
    this.timer = this.win.setTimeout(() => {
      this.timer = null;
      const time = this.win.performance.now();
      this.expire(time);
      this.schedule(time);
    }, Math.ceil(this.requests[0].until - now));
  }

  clear() {
    this.win.clearTimeout(this.timer);
    this.requests.length = 0;
  }
}
