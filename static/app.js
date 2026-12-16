import { apiRequest, closeModal, esc, toast } from './api.js';
import { i18n } from './i18n.js';
import { renderAdminView, renderForceLoginView } from './views/admin.js';
import { renderAuthView } from './views/auth.js';
import { renderDelegateView } from './views/delegate.js';
import { renderManagementView } from './views/management.js';
import { renderTeamView } from './views/team.js';

const state = {
  conference: null,
  committees: [],
  special_services: [],
  me: null,
  page: 'home', // home | delegate | team | management | admin | force_login
};

async function loadPublic() {
  const data = await apiRequest('/conference');
  state.conference = data.conference;
  state.committees = data.committees || [];
  state.special_services = data.special_services || [];
}

async function loadSession() {
  try {
    state.me = await apiRequest('/auth/me');
  } catch (_) {
    state.me = null;
  }
}

function chooseDefaultPage() {
  if (window.location.pathname === '/admin/force-login') {
    state.page = 'force_login';
    return;
  }
  if (!state.me) {
    state.page = 'home';
  } else if (state.me.account_kind === 'delegate') {
    state.page = 'delegate';
  } else if (state.me.account_kind === 'team') {
    state.page = 'team';
  } else if (state.me.account_kind === 'management') {
    state.page = 'management';
  }
}

function renderChrome() {
  const conf = state.conference || {};
  document.getElementById('brand-title').textContent =
    i18n.pick(conf, 'title') || i18n.t('app.brand');
  document.getElementById('brand-sub').textContent = i18n.t('app.subtitle');
  document.getElementById('footer-brand').textContent =
    i18n.pick(conf, 'title') || i18n.t('app.brand');
  document.getElementById('footer-version').textContent = `v${conf.system_version || '0.2.0'}`;

  // Maintenance notice banner
  const maintEl = document.getElementById('maintenance-banner');
  if (conf.maintenance_notice) {
    maintEl.textContent = `${i18n.t('banner.maintenance')}${conf.maintenance_notice}`;
    maintEl.classList.remove('hidden');
  } else {
    maintEl.classList.add('hidden');
  }

  // Force-login impersonation banner
  const impEl = document.getElementById('impersonation-banner');
  if (state.me && state.me.impersonated_by_user_id) {
    impEl.innerHTML = `
      <span>${esc(i18n.t('banner.impersonating', { email: state.me.email }))}</span>
      <button class="btn btn-outline btn-sm" id="exit-imp-btn">${esc(i18n.t('banner.exit_impersonation'))}</button>
    `;
    impEl.classList.remove('hidden');
    impEl.querySelector('#exit-imp-btn').addEventListener('click', async () => {
      await apiRequest('/auth/exit-impersonation', { method: 'POST' });
      toast('Returned to administrator session', 'success');
      await refreshAll();
    });
  } else {
    impEl.classList.add('hidden');
  }

  // Locale dropdown (built from extensible manifest)
  const locSel = document.getElementById('locale-select');
  locSel.innerHTML = i18n.manifest.locales
    .map(
      (l) =>
        `<option value="${esc(l.code)}" ${l.code === i18n.current ? 'selected' : ''}>${esc(l.label)}</option>`
    )
    .join('');

  // Navigation items
  const nav = document.getElementById('nav-links');
  const items = [];
  if (!state.me) {
    items.push(['home', 'nav.home']);
  } else if (state.me.account_kind === 'delegate') {
    items.push(['delegate', 'nav.delegate']);
    if (state.me.extra?.is_team_leader) items.push(['team', 'nav.team']);
  } else if (state.me.account_kind === 'team') {
    items.push(['team', 'nav.team']);
  } else if (state.me.account_kind === 'management') {
    items.push(['management', 'nav.management']);
    const perms = new Set(state.me.permissions || []);
    if (
      perms.has('edit_conference') ||
      perms.has('edit_committee') ||
      perms.has('manage_accounts') ||
      perms.has('update_system')
    ) {
      items.push(['admin', 'nav.admin']);
    }
  }

  nav.innerHTML = items
    .map(
      ([id, key]) =>
        `<button class="nav-btn ${state.page === id ? 'active' : ''}" data-page="${id}">${esc(i18n.t(key))}</button>`
    )
    .join('');
  nav.querySelectorAll('.nav-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      state.page = btn.dataset.page;
      if (window.location.pathname !== '/') window.history.pushState({}, '', '/');
      renderPage();
    });
  });

  // User chip & logout
  const chip = document.getElementById('user-chip');
  const logoutBtn = document.getElementById('logout-btn');
  logoutBtn.textContent = i18n.t('nav.logout');
  if (state.me) {
    const label = state.me.mgmt_role
      ? `${state.me.email} (${state.me.mgmt_role})`
      : state.me.email;
    chip.textContent = label;
    chip.classList.remove('hidden');
    logoutBtn.classList.remove('hidden');
  } else {
    chip.classList.add('hidden');
    logoutBtn.classList.add('hidden');
  }
}

function renderPage() {
  renderChrome();
  const root = document.getElementById('app-root');

  if (state.page === 'force_login') {
    if (state.me && (state.me.permissions || []).includes('force_login')) {
      renderForceLoginView(root, refreshAll);
    } else {
      root.innerHTML = `<div class="notice-box danger">Force-Login requires a logged-in Administrator or Super Team account. <a href="/">Sign in first</a>.</div>`;
    }
    return;
  }

  if (!state.me || state.page === 'home') {
    renderAuthView(root, state, refreshAll);
  } else if (state.page === 'delegate') {
    renderDelegateView(root, state, (target) => {
      state.page = target;
      renderPage();
    });
  } else if (state.page === 'team') {
    renderTeamView(root, state, refreshAll);
  } else if (state.page === 'management') {
    renderManagementView(root, state);
  } else if (state.page === 'admin') {
    renderAdminView(root, state, async () => {
      await loadPublic();
      renderChrome();
    });
  }
}

async function refreshAll() {
  await loadPublic();
  await loadSession();
  chooseDefaultPage();
  renderPage();
}

async function bootstrap() {
  await i18n.init();
  i18n.onChange(() => renderPage());

  document.getElementById('locale-select').addEventListener('change', (e) => {
    i18n.setLocale(e.target.value);
  });

  document.getElementById('brand-home').addEventListener('click', () => {
    if (window.location.pathname !== '/') window.history.pushState({}, '', '/');
    chooseDefaultPage();
    renderPage();
  });

  document.getElementById('logout-btn').addEventListener('click', async () => {
    await apiRequest('/auth/logout', { method: 'POST' });
    state.me = null;
    state.page = 'home';
    toast('Signed out / 已退出登录');
    renderPage();
  });

  document.getElementById('modal-close').addEventListener('click', closeModal);
  document.getElementById('modal-backdrop').addEventListener('click', (e) => {
    if (e.target.id === 'modal-backdrop') closeModal();
  });

  window.addEventListener('popstate', () => {
    chooseDefaultPage();
    renderPage();
  });

  await refreshAll();
}

bootstrap();
