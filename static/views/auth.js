import { apiRequest, esc, formatCountdown, toast, uploadFile } from '../api.js';
import { i18n } from '../i18n.js';

let currentTab = 'delegate_login';

export function renderAuthView(root, state, onAuthenticated) {
  const conf = state.conference || {};
  const deadlines = conf.deadlines || {};
  const committees = state.committees || [];

  const title = i18n.pick(conf, 'title') || i18n.t('app.brand');
  const overview = i18n.pick(conf, 'overview');
  const guide = i18n.pick(conf, 'guide');

  const deadlineCards = [
    ['countdown.round1', deadlines.round1_deadline],
    ['countdown.round2', deadlines.round2_deadline],
    ['countdown.payment', deadlines.payment_deadline],
    ['countdown.full_refund', deadlines.full_refund_deadline],
    ['countdown.half_refund', deadlines.half_refund_deadline],
    ['countdown.start', deadlines.conference_start],
  ]
    .map(
      ([k, val]) => `
      <div class="countdown-card">
        <div class="countdown-label">${esc(i18n.t(k))}</div>
        <div class="countdown-value">${esc(formatCountdown(val, i18n.t('countdown.ended')))}</div>
        <div class="countdown-date">${esc((val || '').replace('T', ' '))}</div>
      </div>`
    )
    .join('');

  root.innerHTML = `
    <section class="hero">
      <h1>${esc(title)}</h1>
      <p>${esc(overview)}</p>
      <div class="countdown-grid">${deadlineCards}</div>
    </section>

    <div class="notice-box gold">
      <strong>${esc(i18n.current.startsWith('zh') ? '用户指引' : 'User Guide')}：</strong>
      ${esc(guide)}
    </div>

    <div class="tabs" id="auth-tabs">
      ${[
        ['delegate_login', 'auth.delegate_login'],
        ['delegate_register', 'auth.delegate_register'],
        ['team_portal', 'auth.team_portal'],
        ['mgmt_login', 'auth.mgmt_login'],
        ['reset_password', 'auth.reset_password'],
      ]
        .map(
          ([id, key]) =>
            `<button class="tab-btn ${currentTab === id ? 'active' : ''}" data-tab="${id}">${esc(i18n.t(key))}</button>`
        )
        .join('')}
    </div>

    <div id="auth-tab-content"></div>

    <div class="card">
      <div class="card-header">
        <h3 class="card-title">${esc(i18n.t('auth.demo_accounts'))}</h3>
      </div>
      <p style="margin:0 0 8px;color:var(--muted);font-size:0.86rem;">${esc(i18n.t('auth.demo_hint'))}</p>
      <div class="demo-chip-list">
        <button class="demo-chip" data-demo="delegate" data-email="lin.wei@zju.edu.cn" data-pw="Delegate123!">
          <strong>林微 (Team Leader / Internal)</strong><br/>lin.wei@zju.edu.cn
        </button>
        <button class="demo-chip" data-demo="delegate" data-email="chen.yu@fudan.edu.cn" data-pw="Delegate123!">
          <strong>陈宇 (UNSC Interview R2)</strong><br/>chen.yu@fudan.edu.cn
        </button>
        <button class="demo-chip" data-demo="team" data-email="team.zju@zjumun.org" data-pw="Delegate123!">
          <strong>浙江大学代表团 (Team / Code 8826)</strong><br/>team.zju@zjumun.org
        </button>
        <button class="demo-chip" data-demo="management" data-email="admin@zjumun.org" data-pw="Admin123!">
          <strong>Admin (All Perms)</strong><br/>admin@zjumun.org
        </button>
        <button class="demo-chip" data-demo="management" data-email="dais.unsc@zjumun.org" data-pw="Admin123!">
          <strong>UNSC Dais (委员会主席团)</strong><br/>dais.unsc@zjumun.org
        </button>
        <button class="demo-chip" data-demo="management" data-email="finance@zjumun.org" data-pw="Admin123!">
          <strong>Finance (财务团队)</strong><br/>finance@zjumun.org
        </button>
        <button class="demo-chip" data-demo="management" data-email="control@zjumun.org" data-pw="Admin123!">
          <strong>Delegate Control (代表控制)</strong><br/>control@zjumun.org
        </button>
      </div>
    </div>
  `;

  root.querySelectorAll('#auth-tabs .tab-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      currentTab = btn.dataset.tab;
      renderAuthView(root, state, onAuthenticated);
    });
  });

  root.querySelectorAll('.demo-chip').forEach((chip) => {
    chip.addEventListener('click', () => {
      const portal = chip.dataset.demo;
      const email = chip.dataset.email;
      const pw = chip.dataset.pw;
      if (portal === 'delegate') currentTab = 'delegate_login';
      else if (portal === 'team') currentTab = 'team_portal';
      else currentTab = 'mgmt_login';
      renderAuthView(root, state, onAuthenticated);
      setTimeout(() => {
        const emailEl = root.querySelector(`[data-login-email="${portal}"]`);
        const pwEl = root.querySelector(`[data-login-pw="${portal}"]`);
        if (emailEl) emailEl.value = email;
        if (pwEl) pwEl.value = pw;
      }, 0);
    });
  });

  const body = root.querySelector('#auth-tab-content');
  if (currentTab === 'delegate_login') {
    renderLoginCard(body, 'delegate', i18n.t('auth.delegate_login'), onAuthenticated);
  } else if (currentTab === 'mgmt_login') {
    renderLoginCard(body, 'management', i18n.t('auth.mgmt_login'), onAuthenticated);
  } else if (currentTab === 'delegate_register') {
    renderDelegateRegister(body, committees, conf.require_id_number !== false, () => {
      currentTab = 'team_portal';
      renderAuthView(root, state, onAuthenticated);
    });
  } else if (currentTab === 'team_portal') {
    renderTeamAuth(body, onAuthenticated);
  } else if (currentTab === 'reset_password') {
    renderPasswordReset(body);
  }
}

function renderLoginCard(container, portal, heading, onAuthenticated) {
  container.innerHTML = `
    <div class="card" style="max-width:520px;">
      <h3 class="card-title" style="margin-bottom:14px;">${esc(heading)}</h3>
      <form id="login-form">
        <div class="form-group">
          <label>${esc(i18n.t('auth.email'))}</label>
          <input type="email" required data-login-email="${portal}" placeholder="name@example.edu.cn" />
        </div>
        <div class="form-group">
          <label>${esc(i18n.t('auth.password'))}</label>
          <input type="password" required data-login-pw="${portal}" />
        </div>
        <button type="submit" class="btn btn-primary">${esc(i18n.t('auth.login_btn'))}</button>
      </form>
    </div>
  `;
  container.querySelector('#login-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      const email = container.querySelector(`[data-login-email="${portal}"]`).value;
      const password = container.querySelector(`[data-login-pw="${portal}"]`).value;
      await apiRequest('/auth/login', {
        method: 'POST',
        body: { email, password, portal },
      });
      toast('Login successful / 登录成功', 'success');
      await onAuthenticated();
    } catch (err) {
      toast(err.message, 'error');
    }
  });
}

function verifyChinaIdClient(raw) {
  const id = (raw || '').trim().toUpperCase();
  if (!/^\d{17}[\dX]$/.test(id)) return false;
  const y = Number(id.slice(6, 10));
  const m = Number(id.slice(10, 12));
  const d = Number(id.slice(12, 14));
  const dt = new Date(Date.UTC(y, m - 1, d));
  if (dt.getUTCFullYear() !== y || dt.getUTCMonth() + 1 !== m || dt.getUTCDate() !== d) return false;
  const weights = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
  const checkChars = '10X98765432';
  let sum = 0;
  for (let i = 0; i < 17; i++) sum += Number(id[i]) * weights[i];
  return id[17] === checkChars[sum % 11];
}

function renderDelegateRegister(container, committees, requireIdNumber, onGoCreateTeam) {
  const committeeOptions = committees
    .map((c) => `<option value="${c.id}">${esc(c.name)}</option>`)
    .join('');

  container.innerHTML = `
    <div class="card">
      <h3 class="card-title" style="margin-bottom:14px;">${esc(i18n.t('auth.delegate_register'))}</h3>
      <form id="delegate-reg-form" class="form-grid">
        <div class="form-group">
          <label>${esc(i18n.t('reg.type'))} *</label>
          <select id="reg-type">
            <option value="normal">${esc(i18n.t('reg.type.normal'))}</option>
            <option value="internal">${esc(i18n.t('reg.type.internal'))}</option>
            <option value="observer">${esc(i18n.t('reg.type.observer'))}</option>
            <option value="faculty_advisor">${esc(i18n.t('reg.type.faculty_advisor'))}</option>
          </select>
        </div>
        <div class="form-group">
          <label>${esc(i18n.t('reg.name'))} *</label>
          <input type="text" id="reg-name" required />
        </div>
        <div class="form-group">
          <label>${esc(i18n.t('reg.gender'))} *</label>
          <select id="reg-gender">
            <option value="男">${esc(i18n.t('reg.male'))}</option>
            <option value="女">${esc(i18n.t('reg.female'))}</option>
            <option value="其他">${esc(i18n.t('reg.other'))}</option>
          </select>
        </div>
        <div class="form-group">
          <label>${esc(i18n.t('reg.school'))} *</label>
          <input type="text" id="reg-school" list="school-datalist" required autocomplete="off" />
          <datalist id="school-datalist"></datalist>
        </div>
        <div class="form-group">
          <label>${esc(i18n.t('reg.mode'))} *</label>
          <select id="reg-mode">
            <option value="individual">${esc(i18n.t('reg.individual'))}</option>
            <option value="team">${esc(i18n.t('reg.team'))}</option>
          </select>
        </div>
        <div class="form-group hidden" id="team-code-group">
          <label>${esc(i18n.t('reg.team_code'))} *</label>
          <input type="text" id="reg-team-code" maxlength="4" placeholder="e.g. 8826" />
          <button type="button" class="btn btn-outline btn-sm" id="goto-create-team" style="margin-top:6px;">
            ${esc(i18n.t('reg.create_team_link'))}
          </button>
        </div>
        <div class="form-group">
          <label>${esc(i18n.t('reg.phone'))} *</label>
          <input type="text" id="reg-phone" required />
        </div>
        ${
          requireIdNumber
            ? `
        <div class="form-group">
          <label>ID Type / 证件类型 *</label>
          <select id="reg-id-type">
            <option value="china_id">Chinese National ID (18-digit auto-verified / 中国居民身份证)</option>
            <option value="passport">Passport / 护照</option>
            <option value="other">Other Government ID / 其他有效证件</option>
          </select>
        </div>
        <div class="form-group">
          <label>${esc(i18n.t('reg.id_card'))} * <span style="font-weight:400;color:var(--muted);">(AES-256 encrypted)</span></label>
          <input type="text" id="reg-idcard" required />
          <span id="idcard-check-hint" style="font-size:0.78rem;"></span>
        </div>`
            : `<div class="form-group full"><div class="notice-box" style="margin:0;">ID / Passport collection is disabled by the conference organizer (本次会议未开启证件号采集).</div></div>`
        }
        <div class="form-group">
          <label>${esc(i18n.t('reg.email_note'))} *</label>
          <input type="email" id="reg-email" required />
        </div>
        <div class="form-group">
          <label>${esc(i18n.t('auth.password'))} *</label>
          <input type="password" id="reg-password" minlength="6" required />
        </div>

        <div class="form-group" id="choice1-group">
          <label>${esc(i18n.t('reg.choice1'))}</label>
          <select id="reg-choice1">
            <option value="">${esc(i18n.t('reg.none'))}</option>
            ${committeeOptions}
          </select>
        </div>
        <div class="form-group" id="choice2-group">
          <label>${esc(i18n.t('reg.choice2'))}</label>
          <select id="reg-choice2">
            <option value="">${esc(i18n.t('reg.none'))}</option>
            ${committeeOptions}
          </select>
        </div>

        <!-- Internal Delegate conditional fields -->
        <div class="form-group full hidden" id="internal-fields">
          <div class="notice-box">
            <strong>${esc(i18n.t('reg.type.internal'))}</strong>
            <div class="form-grid" style="margin-top:10px;">
              <div class="form-group">
                <label>${esc(i18n.t('reg.student_no'))} *</label>
                <input type="text" id="reg-student-no" />
              </div>
              <div class="form-group">
                <label>${esc(i18n.t('reg.college'))} *</label>
                <input type="text" id="reg-college" />
              </div>
              <div class="form-group">
                <label>${esc(i18n.t('reg.enrollment_year'))}</label>
                <input type="text" id="reg-enroll-year" placeholder="2024" />
              </div>
              <div class="form-group">
                <label>${esc(i18n.t('reg.student_photo'))}</label>
                <input type="file" id="reg-student-photo" accept="image/*" />
              </div>
            </div>
          </div>
        </div>

        <!-- Faculty Advisor conditional fields -->
        <div class="form-group full hidden" id="fa-fields">
          <div class="notice-box">
            <strong>${esc(i18n.t('reg.type.faculty_advisor'))}</strong>
            <div class="form-grid" style="margin-top:10px;">
              <div class="form-group">
                <label>${esc(i18n.t('reg.employee_no'))} *</label>
                <input type="text" id="reg-employee-no" />
              </div>
              <div class="form-group">
                <label>${esc(i18n.t('reg.college'))} *</label>
                <input type="text" id="reg-fa-college" />
              </div>
              <div class="form-group full">
                <label>${esc(i18n.t('reg.work_photo'))}</label>
                <input type="file" id="reg-work-photo" accept="image/*" />
              </div>
            </div>
          </div>
        </div>

        <div class="form-group full">
          <button type="submit" class="btn btn-primary">${esc(i18n.t('reg.submit'))}</button>
        </div>
      </form>

      <div id="verify-box" class="notice-box gold hidden" style="margin-top:16px;">
        <h4 style="margin:0 0 8px;">${esc(i18n.t('auth.verify_title'))}</h4>
        <p id="verify-hint" style="margin:0 0 10px;"></p>
        <div class="inline-row">
          <input type="text" id="verify-code-input" placeholder="${esc(i18n.t('auth.verify_code'))}" style="max-width:200px;" />
          <button type="button" class="btn btn-success" id="verify-email-btn">${esc(i18n.t('auth.verify_btn'))}</button>
        </div>
      </div>
    </div>
  `;

  // School autocomplete
  const schoolInput = container.querySelector('#reg-school');
  const datalist = container.querySelector('#school-datalist');
  let timer = null;
  schoolInput.addEventListener('input', () => {
    clearTimeout(timer);
    timer = setTimeout(async () => {
      try {
        const res = await apiRequest(`/schools?q=${encodeURIComponent(schoolInput.value)}`);
        datalist.innerHTML = (res.schools || [])
          .map((s) => `<option value="${esc(s)}"></option>`)
          .join('');
      } catch (_) {}
    }, 200);
  });

  // Conditional toggles
  const modeSel = container.querySelector('#reg-mode');
  const teamCodeGroup = container.querySelector('#team-code-group');
  modeSel.addEventListener('change', () => {
    teamCodeGroup.classList.toggle('hidden', modeSel.value !== 'team');
  });
  container.querySelector('#goto-create-team').addEventListener('click', onGoCreateTeam);

  const typeSel = container.querySelector('#reg-type');
  const syncTypeUI = () => {
    const t = typeSel.value;
    container.querySelector('#internal-fields').classList.toggle('hidden', t !== 'internal');
    container.querySelector('#fa-fields').classList.toggle('hidden', t !== 'faculty_advisor');
    const hideChoices = t === 'observer' || t === 'faculty_advisor';
    container.querySelector('#choice1-group').classList.toggle('hidden', hideChoices);
    container.querySelector('#choice2-group').classList.toggle('hidden', hideChoices);
  };
  typeSel.addEventListener('change', syncTypeUI);

  // Live Chinese National ID checksum feedback
  const idTypeEl = container.querySelector('#reg-id-type');
  const idCardEl = container.querySelector('#reg-idcard');
  const idHintEl = container.querySelector('#idcard-check-hint');
  if (idTypeEl && idCardEl && idHintEl) {
    const checkIdLive = () => {
      const val = idCardEl.value.trim();
      if (!val) {
        idHintEl.textContent = '';
        return;
      }
      if (idTypeEl.value === 'china_id') {
        const ok = verifyChinaIdClient(val);
        idHintEl.style.color = ok ? 'var(--success)' : 'var(--danger)';
        idHintEl.textContent = ok
          ? '✓ Valid 18-digit Chinese National ID checksum / 身份证校验通过'
          : '✗ Invalid 18-digit Chinese National ID or checksum / 身份证号格式或校验位不正确';
      } else {
        idHintEl.style.color = 'var(--muted)';
        idHintEl.textContent = 'Encrypted with AES-256-GCM at rest / 证件号采用 AES-256-GCM 加密存储';
      }
    };
    idTypeEl.addEventListener('change', checkIdLive);
    idCardEl.addEventListener('input', checkIdLive);
  }

  let registeredEmail = '';
  container.querySelector('#delegate-reg-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      let studentPhotoUrl = '';
      let workPhotoUrl = '';
      const spFile = container.querySelector('#reg-student-photo').files[0];
      if (typeSel.value === 'internal' && spFile) {
        const up = await uploadFile('student_ids', spFile);
        studentPhotoUrl = up.url;
      }
      const wpFile = container.querySelector('#reg-work-photo').files[0];
      if (typeSel.value === 'faculty_advisor' && wpFile) {
        const up = await uploadFile('work_cards', wpFile);
        workPhotoUrl = up.url;
      }

      const c1 = container.querySelector('#reg-choice1').value;
      const c2 = container.querySelector('#reg-choice2').value;
      const payload = {
        name: container.querySelector('#reg-name').value,
        gender: container.querySelector('#reg-gender').value,
        school: schoolInput.value,
        participation_mode: modeSel.value,
        team_join_code: modeSel.value === 'team' ? container.querySelector('#reg-team-code').value : null,
        phone: container.querySelector('#reg-phone').value,
        id_type: idTypeEl ? idTypeEl.value : 'none',
        id_card: idCardEl ? idCardEl.value : null,
        email: container.querySelector('#reg-email').value,
        password: container.querySelector('#reg-password').value,
        delegate_type: typeSel.value,
        first_choice_committee_id: c1 ? Number(c1) : null,
        second_choice_committee_id: c2 ? Number(c2) : null,
        student_id_photo: studentPhotoUrl,
        student_no: container.querySelector('#reg-student-no').value,
        college: container.querySelector('#reg-college').value,
        enrollment_year: container.querySelector('#reg-enroll-year').value,
        work_card_photo: workPhotoUrl,
        fa_college: container.querySelector('#reg-fa-college').value,
        employee_no: container.querySelector('#reg-employee-no').value,
      };
      const res = await apiRequest('/auth/register', { method: 'POST', body: payload });
      registeredEmail = res.email;
      toast(res.message, 'success');
      const vbox = container.querySelector('#verify-box');
      vbox.classList.remove('hidden');
      container.querySelector('#verify-hint').textContent =
        `Email sent to ${res.email}. Demo verification code: ${res.verification_code_demo}`;
      container.querySelector('#verify-code-input').value = res.verification_code_demo;
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  container.querySelector('#verify-email-btn').addEventListener('click', async () => {
    try {
      const code = container.querySelector('#verify-code-input').value;
      await apiRequest('/auth/verify-email', {
        method: 'POST',
        body: { email: registeredEmail, code },
      });
      toast('Email verified! You can now sign in. / 邮箱验证成功，请登录！', 'success');
    } catch (err) {
      toast(err.message, 'error');
    }
  });
}

function renderTeamAuth(container, onAuthenticated) {
  container.innerHTML = `
    <div class="grid-2">
      <div class="card">
        <h3 class="card-title" style="margin-bottom:14px;">${esc(i18n.t('team.login_title'))}</h3>
        <form id="team-login-form">
          <div class="form-group">
            <label>${esc(i18n.t('team.email'))}</label>
            <input type="email" required data-login-email="team" />
          </div>
          <div class="form-group">
            <label>${esc(i18n.t('team.password'))}</label>
            <input type="password" required data-login-pw="team" />
          </div>
          <button type="submit" class="btn btn-primary">${esc(i18n.t('auth.login_btn'))}</button>
        </form>
      </div>

      <div class="card">
        <h3 class="card-title" style="margin-bottom:14px;">${esc(i18n.t('team.register_title'))}</h3>
        <form id="team-reg-form">
          <div class="form-group">
            <label>${esc(i18n.t('team.name'))} *</label>
            <input type="text" id="treg-name" required />
          </div>
          <div class="form-group">
            <label>${esc(i18n.t('team.email'))} *</label>
            <input type="email" id="treg-email" required />
          </div>
          <div class="form-group">
            <label>${esc(i18n.t('team.password'))} *</label>
            <input type="password" id="treg-pw" minlength="6" required />
          </div>
          <div class="form-group">
            <label>${esc(i18n.t('team.join_code'))} *</label>
            <input type="text" id="treg-code" minlength="4" maxlength="4" required placeholder="4 chars, e.g. 2026" />
          </div>
          <button type="submit" class="btn btn-gold">${esc(i18n.t('team.register_btn'))}</button>
        </form>
      </div>
    </div>
  `;

  container.querySelector('#team-login-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      await apiRequest('/auth/login', {
        method: 'POST',
        body: {
          email: container.querySelector('[data-login-email="team"]').value,
          password: container.querySelector('[data-login-pw="team"]').value,
          portal: 'team',
        },
      });
      toast('Team login successful / 团队登录成功', 'success');
      await onAuthenticated();
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  container.querySelector('#team-reg-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      const res = await apiRequest('/auth/team/register', {
        method: 'POST',
        body: {
          name: container.querySelector('#treg-name').value,
          public_email: container.querySelector('#treg-email').value,
          password: container.querySelector('#treg-pw').value,
          join_code: container.querySelector('#treg-code').value,
        },
      });
      toast(`Team registered! Join code: ${res.join_code}`, 'success');
      container.querySelector('#team-reg-form').reset();
    } catch (err) {
      toast(err.message, 'error');
    }
  });
}

function renderPasswordReset(container) {
  container.innerHTML = `
    <div class="card" style="max-width:560px;">
      <h3 class="card-title" style="margin-bottom:14px;">${esc(i18n.t('auth.reset_password'))}</h3>
      <div class="form-group">
        <label>${esc(i18n.t('auth.portal_type'))}</label>
        <select id="rst-portal">
          <option value="delegate">Delegate / 代表</option>
          <option value="team">Team / 团队</option>
          <option value="management">Staff / 组委</option>
        </select>
      </div>
      <div class="form-group">
        <label>${esc(i18n.t('auth.email'))}</label>
        <div class="inline-row">
          <input type="email" id="rst-email" style="flex:1;" />
          <button type="button" class="btn btn-outline" id="rst-send">${esc(i18n.t('auth.send_reset_code'))}</button>
        </div>
      </div>
      <div id="rst-demo-msg" class="notice-box gold hidden"></div>
      <div class="form-group">
        <label>${esc(i18n.t('auth.verify_code'))}</label>
        <input type="text" id="rst-code" />
      </div>
      <div class="form-group">
        <label>${esc(i18n.t('auth.new_password'))}</label>
        <input type="password" id="rst-pw" minlength="6" />
      </div>
      <button type="button" class="btn btn-primary" id="rst-confirm">${esc(i18n.t('auth.confirm_reset'))}</button>
    </div>
  `;

  container.querySelector('#rst-send').addEventListener('click', async () => {
    try {
      const res = await apiRequest('/auth/password-reset/request', {
        method: 'POST',
        body: {
          email: container.querySelector('#rst-email').value,
          portal: container.querySelector('#rst-portal').value,
        },
      });
      const box = container.querySelector('#rst-demo-msg');
      box.classList.remove('hidden');
      box.textContent = `${res.message} (Demo code: ${res.reset_code_demo})`;
      container.querySelector('#rst-code').value = res.reset_code_demo;
      toast(res.message, 'success');
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  container.querySelector('#rst-confirm').addEventListener('click', async () => {
    try {
      const res = await apiRequest('/auth/password-reset/confirm', {
        method: 'POST',
        body: {
          email: container.querySelector('#rst-email').value,
          portal: container.querySelector('#rst-portal').value,
          code: container.querySelector('#rst-code').value,
          new_password: container.querySelector('#rst-pw').value,
        },
      });
      toast(res.message, 'success');
    } catch (err) {
      toast(err.message, 'error');
    }
  });
}
