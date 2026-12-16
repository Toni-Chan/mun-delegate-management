import { apiRequest, closeModal, esc, openModal, toast, uploadExcel, uploadFile } from '../api.js';
import { i18n } from '../i18n.js';

let activeTab = 'conference';

export async function renderAdminView(root, state, onReloadPublic) {
  const me = state.me || {};
  const perms = new Set(me.permissions || []);
  const canEditConf =
    perms.has('edit_conference') && (me.mgmt_role === 'admin' || me.mgmt_role === 'super_team');
  const canEditComm = canEditConf || perms.has('edit_committee');

  const tabs = [];
  if (canEditConf) tabs.push(['conference', 'admin.tab.conference']);
  if (canEditComm) tabs.push(['committees', 'admin.tab.committees']);
  if (canEditConf) tabs.push(['special', 'admin.tab.special']);
  if (perms.has('manage_accounts')) tabs.push(['accounts', 'admin.tab.accounts']);
  if (perms.has('update_system') || perms.has('manage_accounts')) {
    tabs.push(['system', 'admin.tab.system']);
  }

  if (!tabs.length) {
    root.innerHTML = `<div class="notice-box danger">You do not have permission to access Administration tabs.</div>`;
    return;
  }
  if (!tabs.some((t) => t[0] === activeTab)) activeTab = tabs[0][0];

  root.innerHTML = `
    <div class="tabs" id="admin-tabs">
      ${tabs
        .map(
          ([id, key]) =>
            `<button class="tab-btn ${activeTab === id ? 'active' : ''}" data-tab="${id}">${esc(i18n.t(key))}</button>`
        )
        .join('')}
    </div>
    <div id="admin-body"><div class="card">${esc(i18n.t('common.loading'))}</div></div>
  `;

  root.querySelectorAll('#admin-tabs .tab-btn').forEach((b) => {
    b.addEventListener('click', () => {
      activeTab = b.dataset.tab;
      renderAdminView(root, state, onReloadPublic);
    });
  });

  const body = root.querySelector('#admin-body');
  try {
    if (activeTab === 'conference') renderConferenceConfig(body, state, onReloadPublic);
    else if (activeTab === 'committees') renderCommitteesAdmin(body, state, canEditConf, onReloadPublic);
    else if (activeTab === 'special') renderSpecialAdmin(body, state, onReloadPublic);
    else if (activeTab === 'accounts') await renderAccountsAdmin(body, state);
    else if (activeTab === 'system') await renderSystemAdmin(body, state, onReloadPublic);
  } catch (err) {
    body.innerHTML = `<div class="notice-box danger">${esc(err.message)}</div>`;
  }
}

/** Standalone hidden Force-Login route (/admin/force-login, SRS 3.7) */
export function renderForceLoginView(root, onSessionChange) {
  root.innerHTML = `
    <div class="card" style="max-width:560px;margin:20px auto;">
      <h2 class="card-title" style="margin-bottom:8px;">${esc(i18n.t('admin.force_login_title'))}</h2>
      <p style="color:var(--muted);font-size:0.88rem;margin-top:0;">${esc(i18n.t('admin.force_login_desc'))}</p>
      <div class="form-group">
        <label>Target Account Type / 目标类型</label>
        <select id="fl-portal">
          <option value="user">Delegate or Staff User / 代表或组委账户</option>
          <option value="team">Team Account / 团队账户</option>
        </select>
      </div>
      <div class="form-group">
        <label>Target Email / 目标邮箱</label>
        <input type="email" id="fl-email" placeholder="lin.wei@zju.edu.cn" />
      </div>
      <button class="btn btn-danger" id="fl-go">Force Login Without Password / 强制登录</button>
    </div>
  `;

  root.querySelector('#fl-go').addEventListener('click', async () => {
    try {
      const res = await apiRequest('/admin/force-login', {
        method: 'POST',
        body: {
          email: root.querySelector('#fl-email').value,
          portal: root.querySelector('#fl-portal').value,
        },
      });
      toast(`Now impersonating ${res.target_email}`, 'success');
      window.history.pushState({}, '', '/');
      await onSessionChange();
    } catch (err) {
      toast(err.message, 'error');
    }
  });
}

function renderConferenceConfig(body, state, onReloadPublic) {
  const c = state.conference;
  const d = c.deadlines || {};
  const pm = c.payment_methods || {};
  const f = c.fees || {};

  body.innerHTML = `
    <div class="card">
      <h3 class="card-title" style="margin-bottom:14px;">Conference Settings, Deadlines, Payment & Fees / 会议初始化与费用设置</h3>
      <form id="conf-form" class="form-grid">
        <div class="form-group"><label>Title (ZH)</label><input id="cf-tzh" value="${esc(c.title_zh)}" /></div>
        <div class="form-group"><label>Title (EN)</label><input id="cf-ten" value="${esc(c.title_en)}" /></div>
        <div class="form-group"><label>Overview (ZH)</label><textarea id="cf-ozh">${esc(c.overview_zh)}</textarea></div>
        <div class="form-group"><label>Overview (EN)</label><textarea id="cf-oen">${esc(c.overview_en)}</textarea></div>
        <div class="form-group"><label>User Guide (ZH)</label><textarea id="cf-gzh">${esc(c.guide_zh)}</textarea></div>
        <div class="form-group"><label>User Guide (EN)</label><textarea id="cf-gen">${esc(c.guide_en)}</textarea></div>

        <div class="form-group"><label>Round 1 Deadline</label><input type="datetime-local" id="cf-r1" value="${esc(d.round1_deadline)}" /></div>
        <div class="form-group"><label>Round 2 Deadline</label><input type="datetime-local" id="cf-r2" value="${esc(d.round2_deadline)}" /></div>
        <div class="form-group"><label>Payment Deadline</label><input type="datetime-local" id="cf-pay" value="${esc(d.payment_deadline)}" /></div>
        <div class="form-group"><label>100% Refund Deadline</label><input type="datetime-local" id="cf-fref" value="${esc(d.full_refund_deadline)}" /></div>
        <div class="form-group"><label>50% Refund Deadline</label><input type="datetime-local" id="cf-href" value="${esc(d.half_refund_deadline)}" /></div>
        <div class="form-group"><label>Conference Start</label><input type="datetime-local" id="cf-start" value="${esc(d.conference_start)}" /></div>
        <div class="form-group"><label>Conference End</label><input type="datetime-local" id="cf-end" value="${esc(d.conference_end)}" /></div>

        <div class="form-group full"><hr style="border:none;border-top:1px solid var(--border);" /></div>

        <div class="form-group"><label>Regular Delegate Fee (CNY)</label><input type="number" step="0.01" id="cf-fnorm" value="${f.normal}" /></div>
        <div class="form-group"><label>Internal Delegate Fee (CNY)</label><input type="number" step="0.01" id="cf-fint" value="${f.internal}" /></div>
        <div class="form-group"><label>Team Leader Fee (CNY)</label><input type="number" step="0.01" id="cf-flead" value="${f.leader}" /></div>
        <div class="form-group"><label>Observer Fee (CNY)</label><input type="number" step="0.01" id="cf-fobs" value="${f.observer}" /></div>
        <div class="form-group"><label>Faculty Advisor Fee (CNY)</label><input type="number" step="0.01" id="cf-ffa" value="${f.faculty_advisor}" /></div>
        <div class="form-group"><label>Hotel Rate / Night (CNY)</label><input type="number" step="0.01" id="cf-fhotel" value="${f.hotel_per_night}" /></div>

        <div class="form-group full"><hr style="border:none;border-top:1px solid var(--border);" /></div>

        <div class="form-group"><label>Bank Name / 开卡银行</label><input id="cf-bname" value="${esc(pm.bank_name)}" /></div>
        <div class="form-group"><label>Bank Card No / 银行卡号</label><input id="cf-bno" value="${esc(pm.bank_card_no)}" /></div>
        <div class="form-group"><label>Bank Holder / 户名</label><input id="cf-bhold" value="${esc(pm.bank_holder)}" /></div>
        <div class="form-group"><label>Alipay Email / 支付宝邮箱</label><input id="cf-aemail" value="${esc(pm.alipay_email)}" /></div>
        <div class="form-group"><label>Alipay Name / 支付宝户名</label><input id="cf-aname" value="${esc(pm.alipay_name)}" /></div>
        <div class="form-group">
          <label>Alipay QR Image Upload / 支付宝二维码上传</label>
          <input type="file" id="cf-aqr-file" accept="image/*" />
          <input type="hidden" id="cf-aqr" value="${esc(pm.alipay_qr_path)}" />
        </div>
        <div class="form-group"><label>Cash Mail Address / 邮寄地址</label><input id="cf-caddr" value="${esc(pm.cash_address)}" /></div>
        <div class="form-group"><label>Cash Recipient / 收件人</label><input id="cf-crec" value="${esc(pm.cash_recipient)}" /></div>
        <div class="form-group"><label>Postal Code / 邮编</label><input id="cf-cpost" value="${esc(pm.cash_postal_code)}" /></div>

        <div class="form-group full">
          <div class="notice-box" style="margin:0;">
            <label style="display:flex;align-items:center;gap:8px;cursor:pointer;">
              <input type="checkbox" id="cf-req-id" ${c.require_id_number !== false ? 'checked' : ''} style="width:auto;" />
              <span><strong>Require National ID / Passport during registration / 注册时要求填写身份证或护照号</strong> (Uncheck for international conferences where lodging does not require ID collection)</span>
            </label>
          </div>
        </div>

        <div class="form-group full">
          <button type="submit" class="btn btn-primary">${esc(i18n.t('common.save'))}</button>
        </div>
      </form>
    </div>
  `;

  body.querySelector('#conf-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      let qrPath = body.querySelector('#cf-aqr').value;
      const qrFile = body.querySelector('#cf-aqr-file').files[0];
      if (qrFile) {
        const up = await uploadFile('qr', qrFile);
        qrPath = up.url;
      }
      await apiRequest('/admin/conference', {
        method: 'PUT',
        body: {
          title_zh: body.querySelector('#cf-tzh').value,
          title_en: body.querySelector('#cf-ten').value,
          overview_zh: body.querySelector('#cf-ozh').value,
          overview_en: body.querySelector('#cf-oen').value,
          guide_zh: body.querySelector('#cf-gzh').value,
          guide_en: body.querySelector('#cf-gen').value,
          round1_deadline: body.querySelector('#cf-r1').value,
          round2_deadline: body.querySelector('#cf-r2').value,
          payment_deadline: body.querySelector('#cf-pay').value,
          full_refund_deadline: body.querySelector('#cf-fref').value,
          half_refund_deadline: body.querySelector('#cf-href').value,
          conference_start: body.querySelector('#cf-start').value,
          conference_end: body.querySelector('#cf-end').value,
          bank_name: body.querySelector('#cf-bname').value,
          bank_card_no: body.querySelector('#cf-bno').value,
          bank_holder: body.querySelector('#cf-bhold').value,
          alipay_email: body.querySelector('#cf-aemail').value,
          alipay_name: body.querySelector('#cf-aname').value,
          alipay_qr_path: qrPath,
          cash_address: body.querySelector('#cf-caddr').value,
          cash_recipient: body.querySelector('#cf-crec').value,
          cash_postal_code: body.querySelector('#cf-cpost').value,
          fee_normal: Number(body.querySelector('#cf-fnorm').value),
          fee_internal: Number(body.querySelector('#cf-fint').value),
          fee_leader: Number(body.querySelector('#cf-flead').value),
          fee_observer: Number(body.querySelector('#cf-fobs').value),
          fee_faculty_advisor: Number(body.querySelector('#cf-ffa').value),
          fee_hotel_per_night: Number(body.querySelector('#cf-fhotel').value),
          require_id_number: body.querySelector('#cf-req-id').checked,
        },
      });
      toast('Conference settings updated / 会议设置已保存', 'success');
      await onReloadPublic();
      renderConferenceConfig(body, state, onReloadPublic);
    } catch (err) {
      toast(err.message, 'error');
    }
  });
}

function renderCommitteesAdmin(body, state, canCreateDelete, onReloadPublic) {
  const me = state.me || {};
  const allCommittees = state.committees || [];
  const committees =
    me.mgmt_role === 'dais' && me.assigned_committee_id
      ? allCommittees.filter((c) => c.id === me.assigned_committee_id)
      : allCommittees;

  body.innerHTML = `
    ${
      canCreateDelete
        ? `<div class="card">
            <h3 class="card-title" style="margin-bottom:12px;">Create Committee / 新增委员会</h3>
            <form id="new-comm-form" class="form-grid">
              <div class="form-group"><label>Committee Name *</label><input id="nc-name" required placeholder="e.g. ECOSOC" /></div>
              <div class="form-group"><label>Topic 1 *</label><input id="nc-t1" required /></div>
              <div class="form-group"><label>Topic 2 (optional)</label><input id="nc-t2" /></div>
              <div class="form-group"><label>Total Delegations</label><input type="number" id="nc-dcount" value="20" min="1" /></div>
              <div class="form-group">
                <label>Execution Type / 会议执行类型</label>
                <select id="nc-exec">
                  <option value="regular">Regular Committee / 常规委员会</option>
                  <option value="special">Special Committee / 特别委员会</option>
                  <option value="crisis_linked">Linked Crisis System / 联动系统</option>
                  <option value="mpc">Main Press Center / 主媒体中心</option>
                </select>
              </div>
              <div class="form-group">
                <label>Delegate Mode / 会议代表模式</label>
                <select id="nc-mode">
                  <option value="single">Single Delegate / 单代表</option>
                  <option value="double">Double Delegate / 双代表</option>
                  <option value="multi">Multi Delegate / 多代表</option>
                  <option value="crisis_linked">Linked Max per Country / 联动上限</option>
                  <option value="mpc">MPC (1 Chief + N Journalists)</option>
                </select>
              </div>
              <div class="form-group"><label>Delegates per Delegation (or MPC Journalists)</label><input type="number" id="nc-per" value="1" min="1" /></div>
              <div class="form-group">
                <label>Round 2 Mode / 第二轮测试类型</label>
                <select id="nc-r2">
                  <option value="none">None / 无</option>
                  <option value="written">Written Test / 笔试</option>
                  <option value="interview">Interview / 面试</option>
                </select>
              </div>
              <div class="form-group"><label>Round 1 Prompt File</label><input type="file" id="nc-r1-file" /></div>
              <div class="form-group"><label>Round 2 Prompt File</label><input type="file" id="nc-r2-file" /></div>
              <div class="form-group full">
                <label>Initial Delegations (comma or newline separated — auto-generates seats / 初始代表团名录，提交后自动生成席位)</label>
                <textarea id="nc-dels" placeholder="中国, 美国, 英国, 法国, 德国"></textarea>
              </div>
              <div class="form-group full"><button type="submit" class="btn btn-primary">Create Committee & Generate Seats</button></div>
            </form>
          </div>`
        : `<div class="notice-box gold">Committee Dais View: You can edit your assigned committee's details, topics, prompts, and add or remove positions/seats.</div>`
    }

    <div class="card">
      <h3 class="card-title" style="margin-bottom:12px;">Committees &amp; Positions (${committees.length})</h3>
      <div class="table-wrap">
        <table>
          <tr><th>ID</th><th>Name & Topics</th><th>Type / Mode</th><th>R2</th><th>Manage Committee &amp; Positions</th><th>Action</th></tr>
          ${committees
            .map(
              (c) => `
              <tr>
                <td>#${c.id}</td>
                <td><strong>${esc(c.name)}</strong><br/><span style="font-size:0.8rem;color:var(--muted);">1: ${esc(c.topic1)}${c.topic2 ? ` · 2: ${esc(c.topic2)}` : ''}</span></td>
                <td><span class="badge badge-info">${esc(c.exec_type)}</span> / ${esc(c.delegate_mode)} (${c.delegates_per_delegation})</td>
                <td><span class="badge badge-gold">${esc(c.round2_type)}</span></td>
                <td>
                  <div class="inline-row">
                    <button class="btn btn-primary btn-sm edit-comm" data-cid="${c.id}">Edit Details / 编辑详情</button>
                    <button class="btn btn-outline btn-sm view-seats" data-cid="${c.id}" data-name="${esc(c.name)}">Manage Seats / 增删席位</button>
                    <button class="btn btn-outline btn-sm add-dels" data-cid="${c.id}" data-name="${esc(c.name)}">+ Batch / Excel</button>
                  </div>
                </td>
                <td>${canCreateDelete ? `<button class="btn btn-danger btn-sm del-comm" data-cid="${c.id}">${esc(i18n.t('common.delete'))}</button>` : '—'}</td>
              </tr>`
            )
            .join('')}
        </table>
      </div>
    </div>
  `;

  body.querySelector('#new-comm-form')?.addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      let r1Path = '';
      let r2Path = '';
      const f1 = body.querySelector('#nc-r1-file').files[0];
      if (f1) r1Path = (await uploadFile('prompts', f1)).url;
      const f2 = body.querySelector('#nc-r2-file').files[0];
      if (f2) r2Path = (await uploadFile('prompts', f2)).url;

      const dels = body
        .querySelector('#nc-dels')
        .value.split(/[\n,，]+/)
        .map((s) => s.trim())
        .filter(Boolean);

      const res = await apiRequest('/admin/committees', {
        method: 'POST',
        body: {
          name: body.querySelector('#nc-name').value,
          topic1: body.querySelector('#nc-t1').value,
          topic2: body.querySelector('#nc-t2').value,
          delegation_count: Number(body.querySelector('#nc-dcount').value),
          exec_type: body.querySelector('#nc-exec').value,
          delegate_mode: body.querySelector('#nc-mode').value,
          delegates_per_delegation: Number(body.querySelector('#nc-per').value),
          round2_type: body.querySelector('#nc-r2').value,
          round1_prompt_path: r1Path,
          round2_prompt_path: r2Path,
          delegations: dels,
        },
      });
      toast(`Committee created with ${res.seats_created} seats!`, 'success');
      await onReloadPublic();
      renderCommitteesAdmin(body, state, canCreateDelete, onReloadPublic);
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  // Edit Committee Details (Item 6 - accessible by Dais for their committee, plus Super/Admin)
  body.querySelectorAll('.edit-comm').forEach((b) => {
    b.addEventListener('click', () => {
      const c = committees.find((x) => x.id === Number(b.dataset.cid));
      const m = openModal(
        `Edit Committee — ${c.name}`,
        `
        <div class="form-grid">
          <div class="form-group"><label>Committee Name</label><input id="ec-name" value="${esc(c.name)}" /></div>
          <div class="form-group"><label>Total Delegations</label><input type="number" id="ec-dcount" value="${c.delegation_count}" min="1" /></div>
          <div class="form-group"><label>Topic 1</label><input id="ec-t1" value="${esc(c.topic1)}" /></div>
          <div class="form-group"><label>Topic 2</label><input id="ec-t2" value="${esc(c.topic2 || '')}" /></div>
          <div class="form-group"><label>Exec Type</label>
            <select id="ec-exec">
              ${['regular', 'special', 'crisis_linked', 'mpc'].map((t) => `<option value="${t}" ${c.exec_type === t ? 'selected' : ''}>${t}</option>`).join('')}
            </select>
          </div>
          <div class="form-group"><label>Delegate Mode</label>
            <select id="ec-mode">
              ${['single', 'double', 'multi', 'crisis_linked', 'mpc'].map((t) => `<option value="${t}" ${c.delegate_mode === t ? 'selected' : ''}>${t}</option>`).join('')}
            </select>
          </div>
          <div class="form-group"><label>Delegates per Delegation</label><input type="number" id="ec-per" value="${c.delegates_per_delegation}" min="1" /></div>
          <div class="form-group"><label>Round 2 Mode</label>
            <select id="ec-r2">
              ${['none', 'written', 'interview'].map((t) => `<option value="${t}" ${c.round2_type === t ? 'selected' : ''}>${t}</option>`).join('')}
            </select>
          </div>
          <div class="form-group"><label>Replace Round 1 Prompt (optional)</label><input type="file" id="ec-r1-f" /></div>
          <div class="form-group"><label>Replace Round 2 Prompt (optional)</label><input type="file" id="ec-r2-f" /></div>
        </div>
        <button class="btn btn-primary" id="ec-save">${esc(i18n.t('common.save'))}</button>
        `
      );
      m.querySelector('#ec-save').addEventListener('click', async () => {
        try {
          let r1Path = null;
          let r2Path = null;
          const f1 = m.querySelector('#ec-r1-f').files[0];
          if (f1) r1Path = (await uploadFile('prompts', f1)).url;
          const f2 = m.querySelector('#ec-r2-f').files[0];
          if (f2) r2Path = (await uploadFile('prompts', f2)).url;
          await apiRequest(`/admin/committees/${c.id}`, {
            method: 'PUT',
            body: {
              name: m.querySelector('#ec-name').value,
              topic1: m.querySelector('#ec-t1').value,
              topic2: m.querySelector('#ec-t2').value,
              delegation_count: Number(m.querySelector('#ec-dcount').value),
              exec_type: m.querySelector('#ec-exec').value,
              delegate_mode: m.querySelector('#ec-mode').value,
              delegates_per_delegation: Number(m.querySelector('#ec-per').value),
              round2_type: m.querySelector('#ec-r2').value,
              round1_prompt_path: r1Path,
              round2_prompt_path: r2Path,
            },
          });
          closeModal();
          toast('Committee updated / 委员会信息已更新', 'success');
          await onReloadPublic();
          renderCommitteesAdmin(body, state, canCreateDelete, onReloadPublic);
        } catch (err) {
          toast(err.message, 'error');
        }
      });
    });
  });

  // Manage Seats (View, Add Position, Remove Position — Item 6)
  const openSeatsManager = async (cid, cname) => {
    const res = await apiRequest(`/mgmt/committees/${cid}/seats`);
    const seats = res.seats || [];
    const m = openModal(
      `Manage Positions / Seats — ${cname} (${seats.length})`,
      `
      <div class="notice-box" style="margin-bottom:12px;">
        <strong>Add Position / 新增席位</strong>
        <div class="inline-row" style="margin-top:8px;">
          <input type="text" id="ns-del" placeholder="Country / Delegation (e.g. 荷兰)" style="flex:1;" />
          <input type="text" id="ns-label" placeholder="Seat Label (optional)" style="flex:1;" />
          <select id="ns-role" style="width:auto;">
            <option value="delegate">delegate</option>
            <option value="editor_in_chief">editor_in_chief</option>
            <option value="journalist">journalist</option>
            <option value="observer">observer</option>
          </select>
          <button class="btn btn-primary btn-sm" id="ns-add">Add / 添加</button>
        </div>
      </div>
      <div class="table-wrap"><table>
        <tr><th>ID</th><th>Delegation</th><th>Seat Label</th><th>Role</th><th>Assigned</th><th>Action</th></tr>
        ${seats
          .map(
            (s) =>
              `<tr><td>#${s.id}</td><td>${esc(s.delegation_name)}</td><td><strong>${esc(s.seat_label)}</strong></td><td>${esc(s.role_type)}</td><td>${s.assigned_delegate_name ? `<span class="badge badge-success">${esc(s.assigned_delegate_name)}</span>` : '<span style="color:var(--muted);">Open</span>'}</td><td><button class="btn btn-danger btn-sm del-seat" data-sid="${s.id}">Remove</button></td></tr>`
          )
          .join('')}
      </table></div>
      `,
      { wide: true }
    );
    m.querySelector('#ns-add').addEventListener('click', async () => {
      try {
        await apiRequest(`/admin/committees/${cid}/seats`, {
          method: 'POST',
          body: {
            delegation_name: m.querySelector('#ns-del').value,
            seat_label: m.querySelector('#ns-label').value || null,
            role_type: m.querySelector('#ns-role').value,
          },
        });
        toast('Position added / 席位已添加', 'success');
        openSeatsManager(cid, cname);
      } catch (err) {
        toast(err.message, 'error');
      }
    });
    m.querySelectorAll('.del-seat').forEach((btn) => {
      btn.addEventListener('click', async () => {
        if (!confirm('Remove this position/seat from the committee?')) return;
        try {
          await apiRequest(`/admin/committees/${cid}/seats/${btn.dataset.sid}`, { method: 'DELETE' });
          toast('Position removed / 席位已移除', 'success');
          openSeatsManager(cid, cname);
        } catch (err) {
          toast(err.message, 'error');
        }
      });
    });
  };

  body.querySelectorAll('.view-seats').forEach((b) => {
    b.addEventListener('click', () => openSeatsManager(Number(b.dataset.cid), b.dataset.name));
  });

  body.querySelectorAll('.add-dels').forEach((b) => {
    b.addEventListener('click', () => {
      const m = openModal(
        `Import / Add Delegations — ${b.dataset.name}`,
        `
        <div class="form-group">
          <label>Upload Excel (.xlsx / .csv) Delegation List (1st column = Delegation Name)</label>
          <div class="inline-row">
            <input type="file" id="imp-del-file" accept=".xlsx,.xls,.csv" />
            <button class="btn btn-gold btn-sm" id="imp-del-btn">Upload & Generate Seats</button>
          </div>
        </div>
        <hr style="border:none;border-top:1px solid var(--border);margin:14px 0;" />
        <div class="form-group">
          <label>Or Add Manually (comma/newline separated / 手动添加代表团)</label>
          <textarea id="man-del-txt" placeholder="意大利, 西班牙, 土耳其"></textarea>
        </div>
        <button class="btn btn-primary btn-sm" id="man-del-btn">Add & Generate Seats</button>
        `
      );
      m.querySelector('#imp-del-btn').addEventListener('click', async () => {
        try {
          const f = m.querySelector('#imp-del-file').files[0];
          const res = await uploadExcel(`/admin/committees/${b.dataset.cid}/delegations/import`, f);
          closeModal();
          toast(`Imported ${res.delegations.length} delegations, created ${res.seats_created} seats!`, 'success');
        } catch (err) {
          toast(err.message, 'error');
        }
      });
      m.querySelector('#man-del-btn').addEventListener('click', async () => {
        try {
          const list = m
            .querySelector('#man-del-txt')
            .value.split(/[\n,，]+/)
            .map((s) => s.trim())
            .filter(Boolean);
          const res = await apiRequest(`/admin/committees/${b.dataset.cid}/delegations`, {
            method: 'POST',
            body: { delegations: list },
          });
          closeModal();
          toast(`Created ${res.seats_created} new seats!`, 'success');
        } catch (err) {
          toast(err.message, 'error');
        }
      });
    });
  });

  body.querySelectorAll('.del-comm').forEach((b) => {
    b.addEventListener('click', async () => {
      if (!confirm('Delete this committee?')) return;
      await apiRequest(`/admin/committees/${b.dataset.cid}`, { method: 'DELETE' });
      toast('Committee deleted', 'success');
      await onReloadPublic();
      renderCommitteesAdmin(body, state, canCreateDelete, onReloadPublic);
    });
  });
}

function renderSpecialAdmin(body, state, onReloadPublic) {
  const list = state.special_services || [];
  body.innerHTML = `
    <div class="card">
      <h3 class="card-title" style="margin-bottom:12px;">Add Special Service / 新增特殊服务项目</h3>
      <form id="new-sp-form" class="form-grid">
        <div class="form-group"><label>Title (ZH) *</label><input id="sp-tzh" required /></div>
        <div class="form-group"><label>Title (EN) *</label><input id="sp-ten" required /></div>
        <div class="form-group"><label>Fee (CNY) *</label><input type="number" step="0.01" id="sp-fee" value="100" required /></div>
        <div class="form-group"><label>Image / Video URL (optional)</label><input type="url" id="sp-media" /></div>
        <div class="form-group"><label>Description (ZH)</label><textarea id="sp-dzh"></textarea></div>
        <div class="form-group"><label>Description (EN)</label><textarea id="sp-den"></textarea></div>
        <div class="form-group full"><button type="submit" class="btn btn-primary">Add Special Service</button></div>
      </form>
    </div>
    <div class="card">
      <h3 class="card-title" style="margin-bottom:12px;">Active Special Services (${list.length})</h3>
      <div class="table-wrap"><table>
        <tr><th>ID</th><th>Title</th><th>Fee</th><th>Description</th><th>Action</th></tr>
        ${list
          .map(
            (s) =>
              `<tr><td>#${s.id}</td><td><strong>${esc(s.title_zh)}</strong><br/>${esc(s.title_en)}</td><td>¥${Number(s.fee).toFixed(2)}</td><td style="font-size:0.82rem;">${esc(s.description_zh)}</td><td><button class="btn btn-danger btn-sm del-sp" data-id="${s.id}">Delete</button></td></tr>`
          )
          .join('')}
      </table></div>
    </div>
  `;

  body.querySelector('#new-sp-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      await apiRequest('/admin/special-services', {
        method: 'POST',
        body: {
          title_zh: body.querySelector('#sp-tzh').value,
          title_en: body.querySelector('#sp-ten').value,
          fee: Number(body.querySelector('#sp-fee').value),
          media_url: body.querySelector('#sp-media').value,
          description_zh: body.querySelector('#sp-dzh').value,
          description_en: body.querySelector('#sp-den').value,
        },
      });
      toast('Special service added', 'success');
      await onReloadPublic();
      renderSpecialAdmin(body, state, onReloadPublic);
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  body.querySelectorAll('.del-sp').forEach((b) => {
    b.addEventListener('click', async () => {
      await apiRequest(`/admin/special-services/${b.dataset.id}`, { method: 'DELETE' });
      toast('Special service deactivated', 'success');
      await onReloadPublic();
      renderSpecialAdmin(body, state, onReloadPublic);
    });
  });
}

async function renderAccountsAdmin(body, state) {
  const res = await apiRequest('/admin/accounts');
  const accounts = res.accounts || [];
  const allPerms = res.all_permissions || [];
  const committees = state.committees || [];

  body.innerHTML = `
    <div class="grid-2">
      <div class="card">
        <h3 class="card-title" style="margin-bottom:10px;">Add Staff / Management Account / 新增管理账户</h3>
        <form id="add-acc-form">
          <div class="form-group"><label>Email *</label><input type="email" id="aa-email" required /></div>
          <div class="form-group"><label>Initial Password *</label><input type="text" id="aa-pw" value="Staff123!" required /></div>
          <div class="form-group">
            <label>Role / 管理角色</label>
            <select id="aa-role">
              <option value="dais">Committee Dais / 委员会主席团</option>
              <option value="academic">Academic Team / 总学术团队</option>
              <option value="finance">Finance Team / 财务团队</option>
              <option value="delegate_control">Delegate Control / 代表控制团队</option>
              <option value="super_team">Super Team / 最高权限团队</option>
              <option value="admin">Administrator / 管理员</option>
            </select>
          </div>
          <div class="form-group">
            <label>Assigned Committee (for Dais / 主席团所属委员会)</label>
            <select id="aa-cid">
              <option value="">All / None</option>
              ${committees.map((c) => `<option value="${c.id}">${esc(c.name)}</option>`).join('')}
            </select>
          </div>
          <button type="submit" class="btn btn-primary btn-sm">Create Account</button>
        </form>
      </div>

      <div class="card">
        <h3 class="card-title" style="margin-bottom:10px;">Batch Import Staff via Excel / CSV / 批量导入账户</h3>
        <p style="font-size:0.84rem;color:var(--muted);">Columns: <code>email, password, role, [committee_id]</code></p>
        <div class="inline-row">
          <input type="file" id="imp-acc-file" accept=".xlsx,.xls,.csv" />
          <button class="btn btn-gold btn-sm" id="imp-acc-btn">Upload & Import</button>
        </div>
        <hr style="border:none;border-top:1px solid var(--border);margin:14px 0;" />
        <p style="font-size:0.84rem;">
          <strong>Force-Login Utility (SRS 3.7):</strong> Available at standalone route <code><a href="/admin/force-login">/admin/force-login</a></code>.
        </p>
      </div>
    </div>

    <div class="card">
      <div class="card-header">
        <h3 class="card-title">All User Accounts (${accounts.length})</h3>
        <div class="inline-row">
          <button class="btn btn-outline btn-sm batch-deact" data-scope="delegates">Batch Deactivate Delegates / 停用全部代表</button>
          <button class="btn btn-outline btn-sm batch-deact" data-scope="non_admin_staff">Batch Deactivate Non-Admin Staff / 停用非管理员组委</button>
          <button class="btn btn-danger btn-sm batch-deact" data-scope="all_non_admin">Batch Deactivate All Non-Admin / 停用所有非管理员</button>
          <button class="btn btn-danger btn-sm" id="btn-deact-accs">Deactivate Selected / 停用所选</button>
        </div>
      </div>
      <div class="table-wrap">
        <table>
          <tr><th></th><th>ID</th><th>Email</th><th>Kind / Role</th><th>Status</th><th>Permissions</th><th>Action</th></tr>
          ${accounts
            .map(
              (a) => {
                const isProtectedAdmin = a.mgmt_role === 'admin';
                return `
              <tr>
                <td>${isProtectedAdmin ? '<span title="Protected Admin">🔒</span>' : `<input type="checkbox" class="acc-cb" value="${a.id}" />`}</td>
                <td>#${a.id}</td>
                <td><strong>${esc(a.email)}</strong>${a.delegate_name ? `<br/><span style="color:var(--muted);">${esc(a.delegate_name)}</span>` : ''}</td>
                <td><span class="badge badge-info">${esc(a.account_kind)}</span> ${a.mgmt_role ? `<span class="badge badge-gold">${esc(a.mgmt_role)}</span>` : ''} ${isProtectedAdmin ? '<span class="badge badge-success">Protected</span>' : ''} ${a.assigned_committee_name ? `<br/><span style="font-size:0.78rem;">${esc(a.assigned_committee_name)}</span>` : ''}</td>
                <td><span class="badge ${a.is_active ? 'badge-success' : 'badge-danger'}">${a.is_active ? 'Active' : 'Disabled'}</span></td>
                <td style="font-size:0.76rem;max-width:260px;">${(a.permissions || []).length ? `${a.permissions.length} perms` : '—'}</td>
                <td>${a.account_kind === 'management' && !isProtectedAdmin ? `<button class="btn btn-outline btn-sm edit-perms" data-uid="${a.id}">Edit Perms / 权限</button>` : '—'}</td>
              </tr>`;
              }
            )
            .join('')}
        </table>
      </div>
    </div>
  `;

  body.querySelector('#add-acc-form').addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      const cidVal = body.querySelector('#aa-cid').value;
      await apiRequest('/admin/accounts', {
        method: 'POST',
        body: {
          accounts: [
            {
              email: body.querySelector('#aa-email').value,
              password: body.querySelector('#aa-pw').value,
              role: body.querySelector('#aa-role').value,
              assigned_committee_id: cidVal ? Number(cidVal) : null,
            },
          ],
        },
      });
      toast('Staff account created', 'success');
      renderAccountsAdmin(body, state);
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  body.querySelector('#imp-acc-btn').addEventListener('click', async () => {
    try {
      const f = body.querySelector('#imp-acc-file').files[0];
      const res = await uploadExcel('/admin/accounts/import', f);
      toast(`Imported ${res.created} staff account(s)`, 'success');
      renderAccountsAdmin(body, state);
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  body.querySelectorAll('.batch-deact').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const scope = btn.dataset.scope;
      if (!confirm(`Batch deactivate scope "${scope}"? Administrator accounts will remain protected.`)) return;
      try {
        const res = await apiRequest('/admin/accounts/batch-deactivate', {
          method: 'POST',
          body: { scope },
        });
        toast(`Batch deactivated ${res.deactivated} account(s)`, 'success');
        renderAccountsAdmin(body, state);
      } catch (err) {
        toast(err.message, 'error');
      }
    });
  });

  body.querySelector('#btn-deact-accs').addEventListener('click', async () => {
    const ids = [...body.querySelectorAll('.acc-cb:checked')].map((c) => Number(c.value));
    if (!ids.length) return toast('Select accounts first', 'error');
    if (!confirm(`Deactivate ${ids.length} selected account(s)?`)) return;
    try {
      await apiRequest('/admin/accounts/deactivate', { method: 'POST', body: { user_ids: ids } });
      toast('Selected accounts deactivated', 'success');
      renderAccountsAdmin(body, state);
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  body.querySelectorAll('.edit-perms').forEach((b) => {
    b.addEventListener('click', () => {
      const acc = accounts.find((x) => x.id === Number(b.dataset.uid));
      const pset = new Set(acc.permissions || []);
      const m = openModal(
        `Granular Permissions — ${acc.email}`,
        `
        <div class="form-group">
          <label><input type="checkbox" id="ep-active" ${acc.is_active ? 'checked' : ''} /> Account Active / 启用账户</label>
        </div>
        <div class="perm-grid">
          ${allPerms
            .map(
              (p) =>
                `<label class="perm-item"><input type="checkbox" class="ep-perm" value="${p}" ${pset.has(p) ? 'checked' : ''} /> ${esc(p)}</label>`
            )
            .join('')}
        </div>
        <button class="btn btn-primary" id="ep-save">${esc(i18n.t('common.save'))}</button>
        `
      );
      m.querySelector('#ep-save').addEventListener('click', async () => {
        const chosen = [...m.querySelectorAll('.ep-perm:checked')].map((c) => c.value);
        await apiRequest(`/admin/accounts/${acc.id}/permissions`, {
          method: 'PUT',
          body: {
            role: acc.mgmt_role,
            assigned_committee_id: acc.assigned_committee_id,
            permissions: chosen,
            is_active: m.querySelector('#ep-active').checked,
          },
        });
        closeModal();
        toast('Permissions updated / 权限已更新', 'success');
        renderAccountsAdmin(body, state);
      });
    });
  });
}

async function renderSystemAdmin(body, state, onReloadPublic) {
  const c = state.conference;
  const logsRes = await apiRequest('/admin/audit-logs');
  const logs = logsRes.logs || [];

  body.innerHTML = `
    <div class="grid-2">
      <div class="card">
        <h3 class="card-title" style="margin-bottom:10px;">System Version & Maintenance Notice / 系统更新与维护</h3>
        <div class="form-group"><label>System Version</label><input id="sys-ver" value="${esc(c.system_version)}" /></div>
        <div class="form-group"><label>Maintenance Notice Banner (empty to hide)</label><input id="sys-notice" value="${esc(c.maintenance_notice)}" /></div>
        <button class="btn btn-primary btn-sm" id="sys-save">Update System / 保存更新</button>
      </div>

      <div class="card">
        <h3 class="card-title" style="margin-bottom:10px;">Database Disaster Backup (SA-1 / IN-2) / 数据库备份</h3>
        <p style="font-size:0.86rem;color:var(--muted);">Generates an atomic SQLite snapshot using <code>VACUUM INTO</code> ready for off-site cloud storage or disaster recovery. Note: National IDs inside the DB are AES-256-GCM encrypted using the separate key file / env var.</p>
        <a class="btn btn-gold" href="/api/admin/backup">Download SQLite Backup (.db) / 下载数据库备份</a>
      </div>
    </div>

    <div class="card" style="border-color:#f3b5b0;">
      <h3 class="card-title" style="color:var(--danger);margin-bottom:8px;">Reset System to Fresh State / 重置系统至初始状态</h3>
      <p style="font-size:0.86rem;color:var(--muted);margin-top:0;">
        Clears all delegates, teams, committees, seats, orders, refunds, special services, uploads, and non-admin accounts.
        Conference basic info is restored to exemplary placeholder text and <strong>only your administrator account</strong> remains.
      </p>
      <div class="inline-row">
        <input type="text" id="reset-confirm-input" placeholder='Type "RESET" to confirm / 输入 RESET 确认' style="max-width:260px;" />
        <button class="btn btn-danger btn-sm" id="btn-reset-system">Reset System / 执行系统重置</button>
      </div>
    </div>

    <div class="card">
      <h3 class="card-title" style="margin-bottom:10px;">Audit Logs (SE-3) / 系统操作审计日志 (${logs.length})</h3>
      <div class="table-wrap">
        <table>
          <tr><th>Time</th><th>Actor</th><th>Action</th><th>Target</th><th>Details</th></tr>
          ${logs
            .map(
              (l) =>
                `<tr><td style="font-size:0.78rem;white-space:nowrap;">${esc(l.created_at.slice(0, 19).replace('T', ' '))}</td><td>${esc(l.actor_email)} <span class="badge badge-info">${esc(l.actor_kind)}</span></td><td><code>${esc(l.action)}</code></td><td>${esc(l.target)}</td><td style="font-size:0.8rem;">${esc(l.details)}</td></tr>`
            )
            .join('')}
        </table>
      </div>
    </div>
  `;

  body.querySelector('#sys-save').addEventListener('click', async () => {
    await apiRequest('/admin/system', {
      method: 'PUT',
      body: {
        system_version: body.querySelector('#sys-ver').value,
        maintenance_notice: body.querySelector('#sys-notice').value,
      },
    });
    toast('System metadata updated', 'success');
    await onReloadPublic();
    renderSystemAdmin(body, state, onReloadPublic);
  });

  body.querySelector('#btn-reset-system')?.addEventListener('click', async () => {
    const val = body.querySelector('#reset-confirm-input').value.trim();
    if (val !== 'RESET') {
      return toast('Please type RESET in the confirmation box first', 'error');
    }
    if (!confirm('FINAL WARNING: Permanently wipe all conference data and reset to fresh exemplary state with only the admin account?')) {
      return;
    }
    try {
      const res = await apiRequest('/admin/reset-system', {
        method: 'POST',
        body: { confirm: 'RESET' },
      });
      toast(res.message, 'success');
      await onReloadPublic();
      renderSystemAdmin(body, state, onReloadPublic);
    } catch (err) {
      toast(err.message, 'error');
    }
  });
}
