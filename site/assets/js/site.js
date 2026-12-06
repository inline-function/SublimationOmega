'use strict';

(function () {
  const base = window.SITE_BASE || '/';
  const storage = {
    get(key, fallback) {
      try {
        return localStorage.getItem(key) || fallback;
      } catch {
        return fallback;
      }
    },
    set(key, value) {
      try {
        localStorage.setItem(key, value);
      } catch {
        /* ignore */
      }
    },
  };

  function setLang(lang) {
    if (lang !== 'zh' && lang !== 'en') return;
    document.documentElement.setAttribute('data-lang', lang);
    document.documentElement.setAttribute('lang', lang === 'zh' ? 'zh-CN' : 'en');
    storage.set('subl-lang', lang);
    document.querySelectorAll('[data-set-lang]').forEach((button) => {
      button.classList.toggle('is-active', button.getAttribute('data-set-lang') === lang);
    });
    document.querySelectorAll('[data-docs-link]').forEach((link) => {
      link.setAttribute('href', `${base}docs/${lang}/`);
    });
  }

  function initLang() {
    const pageLang = document.documentElement.getAttribute('data-lang') || 'zh';
    const isDocsPage = document.body.classList.contains('page-docs');
    setLang(isDocsPage ? pageLang : storage.get('subl-lang', pageLang));
    document.querySelectorAll('[data-set-lang]').forEach((button) => {
      button.addEventListener('click', () => setLang(button.getAttribute('data-set-lang')));
    });
    document.querySelectorAll('[data-lang-target]').forEach((link) => {
      link.addEventListener('click', () => {
        storage.set('subl-lang', link.getAttribute('data-lang-target'));
      });
    });
  }

  function initMenu() {
    const nav = document.querySelector('.site-nav');
    const toggle = document.querySelector('[data-toggle-menu]');
    if (!nav || !toggle) return;
    toggle.addEventListener('click', () => {
      const open = nav.classList.toggle('is-open');
      toggle.setAttribute('aria-expanded', String(open));
    });
  }

  function initSidebar() {
    const shell = document.querySelector('.docs-shell');
    const toggle = document.querySelector('[data-toggle-sidebar]');
    if (!shell || !toggle) return;
    toggle.addEventListener('click', () => {
      const open = shell.classList.toggle('is-open');
      toggle.setAttribute('aria-expanded', String(open));
    });
  }

  function initTabs() {
    document.querySelectorAll('[data-tabs]').forEach((group) => {
      const tabs = Array.from(group.querySelectorAll('[data-tab]'));
      const panels = Array.from(group.querySelectorAll('[data-panel]'));
      tabs.forEach((tab) => {
        tab.addEventListener('click', () => {
          const id = tab.getAttribute('data-tab');
          tabs.forEach((item) => {
            const active = item === tab;
            item.classList.toggle('is-active', active);
            item.setAttribute('aria-selected', String(active));
          });
          panels.forEach((panel) => {
            panel.classList.toggle('is-active', panel.getAttribute('data-panel') === id);
          });
        });
      });
    });
  }

  function initCopy() {
    document.querySelectorAll('[data-copy-code]').forEach((button) => {
      button.addEventListener('click', async () => {
        const block = button.closest('.code-block');
        const code = block && block.querySelector('pre code');
        if (!code) return;
        const text = code.textContent;
        try {
          await navigator.clipboard.writeText(text);
        } catch {
          const area = document.createElement('textarea');
          area.value = text;
          area.style.position = 'fixed';
          area.style.opacity = '0';
          document.body.appendChild(area);
          area.select();
          document.execCommand('copy');
          area.remove();
        }
        const previous = button.textContent;
        button.textContent = 'COPIED!';
        setTimeout(() => {
          button.textContent = previous;
        }, 1200);
      });
    });
  }

  function initFilters() {
    const bar = document.querySelector('[data-filters]');
    const grid = document.querySelector('[data-cart-grid]');
    if (!bar || !grid) return;
    const cards = Array.from(grid.querySelectorAll('[data-tags]'));
    bar.querySelectorAll('[data-filter]').forEach((button) => {
      button.addEventListener('click', () => {
        const filter = button.getAttribute('data-filter');
        bar.querySelectorAll('[data-filter]').forEach((item) => {
          item.classList.toggle('is-active', item === button);
        });
        cards.forEach((card) => {
          const tags = (card.getAttribute('data-tags') || '').split(/\s+/);
          card.hidden = filter !== 'ALL' && !tags.includes(filter);
        });
      });
    });
  }

  function initSearch() {
    const dialog = document.getElementById('search-dialog');
    const input = document.getElementById('search-input');
    const results = document.getElementById('search-results');
    if (!dialog || !input || !results) return;
    let index = null;
    let loading = null;

    async function load() {
      if (index) return index;
      if (!loading) {
        loading = fetch(`${base}search-index.json`)
          .then((response) => (response.ok ? response.json() : []))
          .catch(() => []);
      }
      index = await loading;
      return index;
    }

    function open() {
      if (typeof dialog.showModal === 'function') dialog.showModal();
      else dialog.setAttribute('open', '');
      input.value = '';
      results.innerHTML = '<p class="search-empty">Type to search the docs…</p>';
      setTimeout(() => input.focus(), 0);
      load();
    }

    function close() {
      if (typeof dialog.close === 'function') dialog.close();
      else dialog.removeAttribute('open');
    }

    async function search(query) {
      const items = await load();
      const q = query.trim().toLowerCase();
      if (!q) {
        results.innerHTML = '<p class="search-empty">Type to search the docs…</p>';
        return;
      }
      const matches = items
        .filter((item) => {
          const haystack = `${item.title} ${item.section} ${item.text}`.toLowerCase();
          return haystack.includes(q);
        })
        .sort((a, b) => {
          const at = a.title.toLowerCase().includes(q) ? 0 : 1;
          const bt = b.title.toLowerCase().includes(q) ? 0 : 1;
          return at - bt || a.title.localeCompare(b.title);
        })
        .slice(0, 24);
      if (!matches.length) {
        results.innerHTML = '<p class="search-empty">No matches. Try another word.</p>';
        return;
      }
      results.innerHTML = matches
        .map(
          (item) =>
            `<a class="search-result" href="${item.url}"><b>${escapeHtml(item.title)}</b><span>${escapeHtml(
              item.text.slice(0, 130),
            )}</span></a>`,
        )
        .join('');
    }

    function escapeHtml(value) {
      return String(value)
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/"/g, '&quot;');
    }

    document.querySelectorAll('[data-open-search]').forEach((button) => {
      button.addEventListener('click', open);
    });

    input.addEventListener('input', () => search(input.value));
    input.addEventListener('keydown', (event) => {
      if (event.key === 'Enter') {
        const first = results.querySelector('a');
        if (first) {
          event.preventDefault();
          window.location.href = first.getAttribute('href');
        }
      }
    });

    document.addEventListener('keydown', (event) => {
      const tag = (event.target && event.target.tagName) || '';
      if (event.key === '/' && !/input|textarea|select/i.test(tag)) {
        event.preventDefault();
        open();
      }
      if (event.key === 'Escape' && dialog.open) close();
    });
  }

  function initScanlines() {
    const button = document.querySelector('[data-toggle-scanlines]');
    if (!button) return;
    const apply = (enabled) => {
      document.documentElement.classList.toggle('no-scanlines', !enabled);
      button.classList.toggle('is-active', enabled);
      button.setAttribute('aria-pressed', String(enabled));
      storage.set('subl-scanlines', enabled ? 'on' : 'off');
    };
    apply(storage.get('subl-scanlines', 'on') !== 'off');
    button.addEventListener('click', () => {
      apply(document.documentElement.classList.contains('no-scanlines'));
    });
  }

  document.addEventListener('DOMContentLoaded', () => {
    initLang();
    initMenu();
    initSidebar();
    initTabs();
    initCopy();
    initFilters();
    initSearch();
    initScanlines();
  });
})();