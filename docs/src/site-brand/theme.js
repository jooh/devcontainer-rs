(function () {
    'use strict';

    var STORAGE_KEY = 'site-theme';
    var MDBOOK_KEY = 'mdbook-theme';
    var MDBOOK_THEMES = ['light', 'rust', 'coal', 'navy', 'ayu'];
    var mediaQuery = window.matchMedia('(prefers-color-scheme: dark)');

    var ICONS = {
        auto: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><circle cx="8" cy="8" r="6"/><path d="M8 2a6 6 0 0 1 0 12Z" fill="currentColor" stroke="none"/></svg>',
        light: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><circle cx="8" cy="8" r="3"/><path d="M8 1.5v1.5M8 13v1.5M1.5 8H3M13 8h1.5M3.4 3.4l1.1 1.1M11.5 11.5l1.1 1.1M12.6 3.4l-1.1 1.1M4.5 11.5l-1.1 1.1"/></svg>',
        dark: '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" aria-hidden="true"><path d="M13.5 9.8A5.5 5.5 0 0 1 6.2 2.5a5.5 5.5 0 1 0 7.3 7.3Z"/></svg>'
    };

    var LABELS = {
        auto: 'Auto',
        light: 'Light',
        dark: 'Dark'
    };

    function readPreference() {
        try {
            var stored = localStorage.getItem(STORAGE_KEY);
            if (stored === 'light' || stored === 'dark' || stored === 'auto') {
                return stored;
            }
        } catch (e) {
            // Storage unavailable
        }
        return 'auto';
    }

    function writePreference(pref) {
        try {
            if (pref === 'auto') {
                localStorage.removeItem(STORAGE_KEY);
                localStorage.removeItem(MDBOOK_KEY);
            } else {
                localStorage.setItem(STORAGE_KEY, pref);
                localStorage.setItem(MDBOOK_KEY, pref === 'dark' ? 'coal' : 'light');
            }
        } catch (e) {
            // Storage unavailable
        }
    }

    function resolveTheme(pref) {
        if (pref === 'light' || pref === 'dark') {
            return pref;
        }
        return mediaQuery.matches ? 'dark' : 'light';
    }

    function syncMdBook(resolved) {
        var tomorrow = document.getElementById('mdbook-tomorrow-night-css');
        var highlight = document.getElementById('mdbook-highlight-css');
        var ayu = document.getElementById('mdbook-ayu-highlight-css');
        if (!tomorrow && !highlight) {
            return;
        }
        var html = document.documentElement;
        for (var i = 0; i < MDBOOK_THEMES.length; i++) {
            html.classList.remove(MDBOOK_THEMES[i]);
        }
        html.classList.add(resolved === 'dark' ? 'coal' : 'light');
        if (tomorrow) tomorrow.disabled = resolved !== 'dark';
        if (highlight) highlight.disabled = resolved !== 'light';
        if (ayu) ayu.disabled = true;
    }

    function updateButtons(pref, resolved) {
        var buttons = document.querySelectorAll('[data-theme-toggle]');
        var label = LABELS[pref] || LABELS.auto;
        var title = pref === 'auto'
            ? 'Theme: Auto (' + resolved + ') — click to switch'
            : 'Theme: ' + label + ' — click to switch';
        for (var i = 0; i < buttons.length; i++) {
            var btn = buttons[i];
            btn.innerHTML = (ICONS[pref] || ICONS.auto) +
                '<span class="site-theme-label">' + label + '</span>';
            btn.setAttribute('aria-label', title);
            btn.setAttribute('title', title);
            btn.setAttribute('data-theme-state', pref);
        }
    }

    function applyTheme(pref) {
        var html = document.documentElement;
        if (pref === 'light' || pref === 'dark') {
            html.setAttribute('data-theme', pref);
        } else {
            html.removeAttribute('data-theme');
        }
        var resolved = resolveTheme(pref);
        syncMdBook(resolved);
        updateButtons(pref, resolved);
        window.dispatchEvent(new CustomEvent('site-theme-change', {
            detail: { preference: pref, resolved: resolved }
        }));
    }

    function nextPreference(current) {
        if (current === 'auto') {
            return mediaQuery.matches ? 'light' : 'dark';
        }
        if (current === 'light') {
            return mediaQuery.matches ? 'dark' : 'auto';
        }
        return mediaQuery.matches ? 'auto' : 'light';
    }

    function init() {
        applyTheme(readPreference());

        var buttons = document.querySelectorAll('[data-theme-toggle]');
        for (var i = 0; i < buttons.length; i++) {
            buttons[i].addEventListener('click', function () {
                var next = nextPreference(readPreference());
                writePreference(next);
                applyTheme(next);
            });
        }

        var onMediaChange = function () {
            if (readPreference() === 'auto') {
                applyTheme('auto');
            }
        };
        if (mediaQuery.addEventListener) {
            mediaQuery.addEventListener('change', onMediaChange);
        } else if (mediaQuery.addListener) {
            mediaQuery.addListener(onMediaChange);
        }

        window.addEventListener('storage', function (event) {
            if (event.key === STORAGE_KEY) {
                applyTheme(readPreference());
            }
        });
    }

    window.siteTheme = {
        getPreference: readPreference,
        getResolved: function () { return resolveTheme(readPreference()); },
        setPreference: function (pref) {
            writePreference(pref);
            applyTheme(pref);
        }
    };

    if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', init);
    } else {
        init();
    }
})();
