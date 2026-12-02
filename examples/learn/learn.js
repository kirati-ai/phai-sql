// เรียน SQL กับ Phai (Phai Studio's help.js) - the sidebar: folding groups (remembered), putting it away and back,
// and a search box over its links. Works with storage blocked too (a file opened from disk,
// a private window): it then just forgets between pages.
(function () {
  'use strict';
  var KEY_FOLDS = 'phai-learn-folds';     // {group's data-key: open?} for the groups the reader opened or folded
  var KEY_HIDDEN = 'phai-learn-hidden';   // the sidebar put away (wide screens)
  var nav = document.getElementById('nav');
  if (!nav) return;

  function load(key, fallback) {
    try { var v = localStorage.getItem(key); return v === null ? fallback : JSON.parse(v); } catch (e) { return fallback; }
  }
  function save(key, value) {
    try { localStorage.setItem(key, JSON.stringify(value)); } catch (e) { /* not remembered */ }
  }

  // --- folding groups ---------------------------------------------------------------------
  var groups = Array.prototype.slice.call(nav.querySelectorAll('details.grp'));
  var folds = load(KEY_FOLDS, {});
  var here = nav.querySelector('a.here');
  var restoring = true;
  groups.forEach(function (d) {
    var holdsHere = here && d.contains(here);
    // The page's own group is always open; the rest as the reader left them, or as the guide
    // starts (data-folded: Toolbox and Rust Language folded, Phai Studio open).
    var key = d.dataset.key;
    d.open = holdsHere || (key in folds ? folds[key] : !d.dataset.folded);
    d.addEventListener('toggle', function () {
      if (searching || restoring) return;
      var now = load(KEY_FOLDS, {});
      now[key] = d.open;
      save(KEY_FOLDS, now);
    });
  });
  // toggle events from setting .open above come after this script: not the reader's doing.
  setTimeout(function () { restoring = false; }, 0);
  // The current page's link in the middle of the sidebar - the sidebar alone scrolled, up and down
  // only (scrollIntoView also moved a phone's hidden drawer sideways).
  if (here) nav.scrollTop = here.getBoundingClientRect().top - nav.getBoundingClientRect().top - nav.clientHeight / 2;

  // --- putting the sidebar away -----------------------------------------------------------
  var narrow = window.matchMedia('(max-width: 860px)');
  function setHidden(hidden) {
    if (narrow.matches) {
      document.body.classList.toggle('nav-drawn', !hidden);
    } else {
      document.documentElement.classList.toggle('nav-hidden', hidden);
      save(KEY_HIDDEN, hidden);
    }
  }
  // (the page's head already put a remembered nav-hidden on <html>, before the first paint)
  requestAnimationFrame(function () { document.documentElement.classList.add('nav-ready'); });
  nav.querySelector('.nav-close').addEventListener('click', function () { setHidden(true); });
  document.querySelector('.nav-open').addEventListener('click', function () { setHidden(false); });
  document.querySelector('.nav-shade').addEventListener('click', function () { setHidden(true); });
  document.addEventListener('keydown', function (e) {
    if (e.key === 'Escape' && document.body.classList.contains('nav-drawn')) setHidden(true);
  });

  // --- search -----------------------------------------------------------------------------
  var searching = false;
  var box = nav.querySelector('.nav-search');
  var none = nav.querySelector('.nav-none');
  var before = null;
  box.addEventListener('input', function () {
    var q = box.value.trim().toLowerCase();
    if (q && !searching) {
      searching = true;
      before = groups.map(function (d) { return d.open; });
    }
    var any = false;
    nav.querySelectorAll('.nav-body a').forEach(function (a) {
      var hit = !q || a.textContent.toLowerCase().indexOf(q) >= 0;
      a.hidden = !hit;
      any = any || hit;
    });
    groups.forEach(function (d, i) {
      var shown = d.querySelectorAll('a:not([hidden])').length > 0;
      d.hidden = q && !shown;
      if (q) d.open = shown; else if (before) d.open = before[i];
    });
    none.hidden = any;
    if (!q) { searching = false; before = null; }
  });
  box.addEventListener('keydown', function (e) {
    if (e.key === 'Enter') {
      var first = nav.querySelector('.nav-body a:not([hidden])');
      if (first) location.href = first.getAttribute('href');
    }
    if (e.key === 'Escape') { box.value = ''; box.dispatchEvent(new Event('input')); }
  });
})();

// The guide's own: a copy button on each SQL example.
(function () {
  'use strict';
  var th = document.documentElement.lang === 'th';
  document.querySelectorAll('.code').forEach(function (box) {
    var b = box.querySelector('.copy');
    if (!b) return;
    b.title = th ? 'คัดลอก' : 'Copy';
    b.addEventListener('click', function () {
      var text = box.querySelector('pre').innerText;
      var done = function () { b.classList.add('done'); b.title = th ? 'คัดลอกแล้ว' : 'Copied'; setTimeout(function () { b.classList.remove('done'); b.title = th ? 'คัดลอก' : 'Copy'; }, 1400); };
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).then(done, function () {});
      } else {
        var t = document.createElement('textarea'); t.value = text; document.body.appendChild(t); t.select();
        try { document.execCommand('copy'); done(); } catch (e) {}
        document.body.removeChild(t);
      }
    });
  });
})();
