(() => {
  // The record of the YouTube watch page's interactions (M20 step 6b): numbers, booleans and
  // tag names only, no text of the page. The same text runs in Chromium and in swb.
  const rd = (n) => Math.round(n * 100) / 100;
  const r = (e) => {
    if (!e) return null;
    const b = e.getBoundingClientRect();
    return [rd(b.x), rd(b.y), rd(b.width), rd(b.height)];
  };
  const vis = (e) => {
    const b = e.getBoundingClientRect();
    return b.width > 0 && b.height > 0 && getComputedStyle(e).visibility !== 'hidden';
  };
  const all = (s, root) => [...(root || document).querySelectorAll(s)];
  const shown = (s, root) => all(s, root).filter(vis);
  const q = (s) => document.querySelector(s);
  const tag = (e) => (e ? e.tagName.toLowerCase() + (e.id ? '#' + e.id : '') : null);
  // The popups and dialogs that are open: the consent dialog is not one of them.
  const dialogs = shown('tp-yt-paper-dialog').filter((d) => !d.closest('ytd-consent-bump-v2-lightbox'));
  const dropdowns = shown('tp-yt-iron-dropdown');
  const parts = (root) =>
    shown('*', root)
      .filter((e) => e.tagName.includes('-'))
      .slice(0, 14);
  const listbox = dropdowns.length ? dropdowns[0].querySelector('tp-yt-paper-listbox') : null;
  const items = listbox ? [...listbox.children] : [];
  const box = q('.ytSearchboxComponentSuggestionsContainer');
  const sugs = shown('.ytSuggestionComponentSuggestion');
  const drawer = q('tp-yt-app-drawer#guide');
  const entries = shown('ytd-guide-entry-renderer');
  const overlays = all('animated-thumbnail-overlay-view-model');
  const overlay = overlays.find(vis) || null;
  const oimg = overlay ? overlay.querySelector('img') : null;
  const lock = shown('ytd-watch-next-secondary-results-renderer yt-lockup-view-model')[1] || null;
  const menu = lock ? lock.querySelector('.ytLockupMetadataViewModelMenuButton') : null;
  const input = q('input[name="search_query"]');
  const complete = performance
    .getEntriesByType('resource')
    .filter((e) => e.name.includes('/complete/search')).length;
  return {
    scrollY: Math.round(window.scrollY),
    docHeight: document.documentElement.scrollHeight,
    active: tag(document.activeElement),
    page: {
      masthead: r(q('ytd-masthead')),
      searchbox: r(q('yt-searchbox')),
      flexy: r(q('ytd-watch-flexy')),
      primary: r(q('ytd-watch-flexy #primary')),
      secondary: r(q('ytd-watch-flexy #secondary')),
      metadata: r(q('ytd-watch-metadata')),
      lockup: r(lock),
    },
    more: {
      dropdowns: dropdowns.map(r),
      popups: shown('ytd-menu-popup-renderer').map(r),
      items: items.length,
      itemBoxes: items.slice(0, 3).map(r),
      itemTags: items.slice(0, 3).map(tag),
    },
    share: {
      dialogs: dialogs.map(r),
      parts: dialogs.length ? parts(dialogs[0]).map(r) : [],
      partTags: dialogs.length ? parts(dialogs[0]).map(tag) : [],
      targets: dialogs.length ? shown('yt-share-target-renderer', dialogs[0]).length : 0,
      scrim: shown('tp-yt-iron-overlay-backdrop').map(r),
    },
    search: {
      focused: document.activeElement === input,
      valueLength: input ? input.value.length : -1,
      container: r(box),
      suggestions: sugs.length,
      first: sugs.slice(0, 3).map(r),
      last: r(sugs[sugs.length - 1] || null),
      completeRequests: complete,
    },
    guide: {
      opened: drawer ? drawer.hasAttribute('opened') : null,
      drawer: drawer && vis(drawer) ? r(drawer) : null,
      renderer: r(shown('ytd-guide-renderer')[0] || null),
      entries: entries.length,
      first: entries.slice(0, 3).map(r),
      mini: r(shown('ytd-mini-guide-renderer')[0] || null),
      scrim: r(shown('tp-yt-app-drawer#guide #scrim')[0] || null),
    },
    hover: {
      overlays: overlays.length,
      overlay: r(overlay),
      img: r(oimg),
      loaded: oimg ? oimg.complete && oimg.naturalWidth > 0 : null,
      natural: oimg ? [oimg.naturalWidth, oimg.naturalHeight] : null,
      menuVisible: menu ? menu.classList.contains('ytLockupMetadataViewModelVisible') : null,
      hovered: lock ? lock.matches(':hover') : null,
    },
  };
})()
