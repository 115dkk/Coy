// Opens each address of TRIAL_URLS and keeps a picture of it.
window.trial = async () => {
  for (const url of env('TRIAL_URLS').split(' ').filter(Boolean)) {
    await go(url);
    await wait(2500);
    await picture(new URL(url).hostname.replace('www.', ''));
  }
};
