import { apiRequest, closeModal, esc, formatCountdown, openModal, toast } from '../api.js';
import { i18n } from '../i18n.js';

let activeTab = 'overview';
let sortBy = 'reg_no';
let sortDir = 'asc';
let searchQ = '';
let r2Priority = true;

export async function renderManagementView(root, state) {
  const me = state.me;
  const perms = new Set(me.permissions || []);
  const has = (p) => perms.has(p);

  const tabs = [['overview', 'mgmt.tab.overview', true]];
  if (has('view_delegates')) tabs.push(['delegates', 'mgmt.tab.delegates', true]);
  if (has('drop_delegate')) tabs.push(['dropped', 'mgmt.tab.dropped', true]);
  if (has('verify_internal') || has('verify_fa')) tabs.push(['verify', 'mgmt.tab.verify', true]);
  if (has('assign_committee')) tabs.push(['round1', 'mgmt.tab.round1', true]);
  if (has('assign_seat')) tabs.push(['round2', 'mgmt.tab.round2', true]);
  if (has('view_payments')) tabs.push(['payments', 'mgmt.tab.payments', true]);
  if (has('manage_special_services')) tabs.push(['special', 'mgmt.tab.special', true]);
  tabs.push(['sms', 'mgmt.tab.sms', true]);

  if (!tabs.some((t) => t[0] === activeTab)) activeTab = 'overview';

  root.innerHTML = `
    <div class="tabs" id="mgmt-tabs">
      ${tabs
        .map(
          ([id, key]) =>
            `<button class="tab-btn ${activeTab === id ? 'active' : ''}" data-tab="${id}">${esc(i18n.t(key))}</button>`
        )
        .join('')}
    </div>
    <div id="mgmt-body"><div class="card">${esc(i18n.t('common.loading'))}</div></div>
  `;

  root.querySelectorAll('#mgmt-tabs .tab-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      activeTab = btn.dataset.tab;
      renderManagementView(root, state);
    });
  });

  const body = root.querySelector('#mgmt-body');
  try {
    if (activeTab === 'overview') await renderOverview(body, state);
    else if (activeTab === 'delegates') await renderDelegates(body, state, false, perms);
    else if (activeTab === 'dropped') await renderDelegates(body, state, true, perms);
    else if (activeTab === 'verify') await renderVerification(body, perms);
    else if (activeTab === 'round1') await renderRound1(body, state);
    else if (activeTab === 'round2') await renderRound2(body, state);
    else if (activeTab === 'payments') await renderPayments(body, perms);
    else if (activeTab === 'special') await renderSpecialRoster(body);
    else if (activeTab === 'sms') await renderSmsPanel(body, state);
  } catch (err) {
    body.innerHTML = `<div class="notice-box danger">${esc(err.message)}</div>`;
  }
}

async function renderOverview(body, state) {
  const data = await apiRequest('/mgmt/dashboard');
  const s = data.stats;
  const deadlines = state.conference?.deadlines || {};

  body.innerHTML = `
    <div class="kpi-grid">
      <div class="kpi-card"><div class="kpi-label">Total Registered / 报名总人数</div><div class="kpi-num">${s.total_registered}</div></div>
      <div class="kpi-card warn"><div class="kpi-label">Unassigned Committee / 未分配委员会</div><div class="kpi-num">${s.unassigned_committee}</div></div>
      <div class="kpi-card gold"><div class="kpi-label">Committee Only / 已分委未分席</div><div class="kpi-num">${s.committee_assigned_no_seat}</div></div>
      <div class="kpi-card success"><div class="kpi-label">Seat Assigned / 已分配席位</div><div class="kpi-num">${s.seat_assigned}</div></div>
      <div class="kpi-card success"><div class="kpi-label">${s.paid_metric_type === 'hotel_fee' ? 'Paid Hotel / 已缴住宿费' : 'Paid Conf Fee / 已缴会费'}</div><div class="kpi-num">${s.paid_count}</div></div>
      <div class="kpi-card"><div class="kpi-label">Pending Orders / 待确认订单</div><div class="kpi-num">${s.pending_orders}</div></div>
      <div class="kpi-card warn"><div class="kpi-label">Pending Internal/FA / 待审校内与教师</div><div class="kpi-num">${s.pending_internal + s.pending_fa}</div></div>
      <div class="kpi-card"><div class="kpi-label">Dropped / 已退会 (请求:${s.drop_requests_count})</div><div class="kpi-num">${s.dropped_count}</div></div>
    </div>

    <div class="card">
      <h3 class="card-title" style="margin-bottom:10px;">Deadlines Countdown / 会议重要时间节点</h3>
      <div class="grid-3">
        ${[
          ['countdown.round1', deadlines.round1_deadline],
          ['countdown.round2', deadlines.round2_deadline],
          ['countdown.payment', deadlines.payment_deadline],
          ['countdown.full_refund', deadlines.full_refund_deadline],
          ['countdown.half_refund', deadlines.half_refund_deadline],
          ['countdown.start', deadlines.conference_start],
        ]
          .map(
            ([k, v]) =>
              `<div class="notice-box" style="margin:0;"><strong>${esc(i18n.t(k))}</strong><br/>${esc(formatCountdown(v, i18n.t('countdown.ended')))} <span style="color:var(--muted);font-size:0.78rem;">(${esc((v || '').replace('T', ' '))})</span></div>`
          )
          .join('')}
      </div>
    </div>

    <div class="card">
      <h3 class="card-title" style="margin-bottom:10px;">Team Statistics / 团队信息统计 (${data.teams.length})</h3>
      <div class="table-wrap">
        <table>
          <tr><th>ID</th><th>Team Name</th><th>Email</th><th>Join Code</th><th>Leader</th><th>Members</th></tr>
          ${data.teams
            .map(
              (t) =>
                `<tr><td>#${t.id}</td><td><strong>${esc(t.name)}</strong></td><td>${esc(t.public_email)}</td><td><code>${esc(t.join_code)}</code></td><td>${esc(t.leader_name || '—')}</td><td>${t.member_count}</td></tr>`
            )
            .join('')}
        </table>
      </div>
    </div>
  `;
}

async function renderDelegates(body, state, dropped, perms) {
  const qs = new URLSearchParams({
    dropped: String(dropped),
    sort_by: sortBy,
    sort_dir: sortDir,
    q: searchQ,
  });
  const res = await apiRequest(`/mgmt/delegates?${qs}`);
  const list = res.delegates || [];

  body.innerHTML = `
    <div class="card">
      <div class="card-header">
        <h3 class="card-title">${dropped ? 'Dropped Delegates / 已退会代表管理' : 'Active Delegates / 代表信息管理'} (${list.length})</h3>
        <div class="inline-row">
          <input type="text" id="del-search" value="${esc(searchQ)}" placeholder="Search name/school/email/phone..." style="width:230px;" />
          <button class="btn btn-outline btn-sm" id="del-search-btn">${esc(i18n.t('common.search'))}</button>
          ${!dropped ? `<a class="btn btn-gold btn-sm" href="/api/mgmt/delegates/export?dropped=false">${esc(i18n.t('common.export_excel'))}</a>` : ''}
        </div>
      </div>

      <div class="table-wrap">
        <table>
          <tr>
            <th class="sortable" data-sort="reg_no">Reg#</th>
            <th class="sortable" data-sort="name">Name</th>
            <th class="sortable" data-sort="school">School</th>
            <th>Contact / ID Card</th>
            <th class="sortable" data-sort="delegate_type">Type</th>
            <th class="sortable" data-sort="committee">Committee / Seat</th>
            <th class="sortable" data-sort="paid">Paid / Pending</th>
            <th>Actions</th>
          </tr>
          ${
            list.length
              ? list
                  .map(
                    (d) => `
                  <tr>
                    <td>#${d.reg_no} ${d.drop_requested ? '<span class="badge badge-danger">Drop Req</span>' : ''}</td>
                    <td><strong>${esc(d.name)}</strong> (${esc(d.gender)})${d.pending_email ? `<br/><span class="badge badge-warn">Email→${esc(d.pending_email)}</span>` : ''}</td>
                    <td>${esc(d.school)}${d.team_name ? `<br/><span class="badge badge-info">${esc(d.team_name)}</span>` : ''}</td>
                    <td style="font-size:0.8rem;">${esc(d.email)}<br/>${esc(d.phone)}<br/>ID: <code>${esc(d.id_card)}</code></td>
                    <td>${esc(d.delegate_type)}</td>
                    <td>${esc(d.assigned_committee_name || '—')}${d.assigned_seat_label ? `<br/><span class="badge badge-success">${esc(d.assigned_seat_label)}</span>` : ''}</td>
                    <td>¥${Number(d.paid_total).toFixed(0)} / <span style="color:var(--muted);">¥${Number(d.pending_total).toFixed(0)}</span></td>
                    <td>
                      <div class="inline-row">
                        ${!dropped && perms.has('edit_delegates') ? `<button class="btn btn-outline btn-sm edit-del" data-uid="${d.user_id}">${esc(i18n.t('common.edit'))}</button>` : ''}
                        ${!dropped && perms.has('drop_delegate') ? `<button class="btn btn-danger btn-sm drop-del" data-uid="${d.user_id}">Drop / 退会</button>` : ''}
                        ${dropped && perms.has('drop_delegate') ? `<button class="btn btn-success btn-sm restore-del" data-uid="${d.user_id}">Restore / 取消退会</button>` : ''}
                      </div>
                    </td>
                  </tr>`
                  )
                  .join('')
              : `<tr><td colspan="8" style="text-align:center;color:var(--muted);">${esc(i18n.t('common.no_data'))}</td></tr>`
          }
        </table>
      </div>
    </div>
  `;

  body.querySelector('#del-search-btn').addEventListener('click', () => {
    searchQ = body.querySelector('#del-search').value;
    renderDelegates(body, state, dropped, perms);
  });

  body.querySelectorAll('th.sortable').forEach((th) => {
    th.addEventListener('click', () => {
      if (sortBy === th.dataset.sort) sortDir = sortDir === 'asc' ? 'desc' : 'asc';
      else {
        sortBy = th.dataset.sort;
        sortDir = 'asc';
      }
      renderDelegates(body, state, dropped, perms);
    });
  });

  body.querySelectorAll('.edit-del').forEach((btn) => {
    btn.addEventListener('click', () => {
      const d = list.find((x) => x.user_id === Number(btn.dataset.uid));
      const m = openModal(
        `Edit Delegate #${d.reg_no} — ${d.name}`,
        `
        <div class="form-grid">
          <div class="form-group"><label>Name</label><input id="ed-name" value="${esc(d.name)}" /></div>
          <div class="form-group"><label>Gender</label><input id="ed-gender" value="${esc(d.gender)}" /></div>
          <div class="form-group"><label>School</label><input id="ed-school" value="${esc(d.school)}" /></div>
          <div class="form-group"><label>Phone</label><input id="ed-phone" value="${esc(d.phone)}" /></div>
          <div class="form-group"><label>Email</label><input id="ed-email" value="${esc(d.email)}" /></div>
          <div class="form-group"><label>ID Card</label><input id="ed-idcard" value="${esc(d.id_card)}" /></div>
          <div class="form-group"><label>Type</label>
            <select id="ed-type">
              ${['normal', 'internal', 'observer', 'faculty_advisor'].map((t) => `<option value="${t}" ${d.delegate_type === t ? 'selected' : ''}>${t}</option>`).join('')}
            </select>
          </div>
          ${d.pending_email ? `<div class="form-group full"><label><input type="checkbox" id="ed-approve-email" checked /> Approve email change to <strong>${esc(d.pending_email)}</strong></label></div>` : ''}
        </div>
        <button class="btn btn-primary" id="ed-save">${esc(i18n.t('common.save'))}</button>
        `
      );
      m.querySelector('#ed-save').addEventListener('click', async () => {
        try {
          await apiRequest(`/mgmt/delegates/${d.user_id}`, {
            method: 'PUT',
            body: {
              name: m.querySelector('#ed-name').value,
              gender: m.querySelector('#ed-gender').value,
              school: m.querySelector('#ed-school').value,
              phone: m.querySelector('#ed-phone').value,
              email: m.querySelector('#ed-email').value,
              id_card: m.querySelector('#ed-idcard').value,
              delegate_type: m.querySelector('#ed-type').value,
              approve_pending_email: !!m.querySelector('#ed-approve-email')?.checked,
            },
          });
          closeModal();
          toast('Delegate updated / 代表信息已更新', 'success');
          renderDelegates(body, state, dropped, perms);
        } catch (err) {
          toast(err.message, 'error');
        }
      });
    });
  });

  body.querySelectorAll('.drop-del').forEach((btn) => {
    btn.addEventListener('click', async () => {
      if (!confirm('Mark this delegate as dropped? / 确认为该代表办理退会？')) return;
      try {
        await apiRequest(`/mgmt/delegates/${btn.dataset.uid}/drop`, { method: 'POST' });
        toast('Delegate moved to dropped list', 'success');
        renderDelegates(body, state, dropped, perms);
      } catch (err) {
        toast(err.message, 'error');
      }
    });
  });

  body.querySelectorAll('.restore-del').forEach((btn) => {
    btn.addEventListener('click', async () => {
      try {
        await apiRequest(`/mgmt/delegates/${btn.dataset.uid}/restore`, { method: 'POST' });
        toast('Delegate restored / 已取消退会', 'success');
        renderDelegates(body, state, dropped, perms);
      } catch (err) {
        toast(err.message, 'error');
      }
    });
  });
}

async function renderVerification(body, perms) {
  const res = await apiRequest('/mgmt/delegates?dropped=false');
  const all = res.delegates || [];
  const internals = all.filter((d) => d.internal_status !== 'none');
  const fas = all.filter((d) => d.fa_status !== 'none');

  body.innerHTML = `
    ${
      perms.has('verify_internal')
        ? `<div class="card">
            <h3 class="card-title" style="margin-bottom:12px;">Internal Delegate Verification / 校内代表审核 (${internals.length})</h3>
            <div class="table-wrap"><table>
              <tr><th>Reg#</th><th>Name</th><th>Student No / College / Year</th><th>Student ID Photo</th><th>Status</th><th>Action</th></tr>
              ${
                internals.length
                  ? internals
                      .map(
                        (d) => `
                      <tr>
                        <td>#${d.reg_no}</td>
                        <td><strong>${esc(d.name)}</strong><br/>${esc(d.school)}</td>
                        <td>${esc(d.student_no)} · ${esc(d.college)} · ${esc(d.enrollment_year)}</td>
                        <td>${d.student_id_photo ? `<a href="${esc(d.student_id_photo)}" target="_blank"><img src="${esc(d.student_id_photo)}" class="preview-img" style="max-height:72px;" /></a>` : '—'}</td>
                        <td><span class="badge ${d.internal_status === 'approved' ? 'badge-success' : d.internal_status === 'declined' ? 'badge-danger' : 'badge-warn'}">${esc(d.internal_status)}</span></td>
                        <td>
                          <div class="inline-row">
                            <button class="btn btn-success btn-sm rev-int" data-uid="${d.user_id}" data-ok="true">${esc(i18n.t('common.approve'))}</button>
                            <button class="btn btn-danger btn-sm rev-int" data-uid="${d.user_id}" data-ok="false">${esc(i18n.t('common.decline'))}</button>
                          </div>
                        </td>
                      </tr>`
                      )
                      .join('')
                  : `<tr><td colspan="6" style="text-align:center;color:var(--muted);">${esc(i18n.t('common.no_data'))}</td></tr>`
              }
            </table></div>
          </div>`
        : ''
    }

    ${
      perms.has('verify_fa')
        ? `<div class="card">
            <h3 class="card-title" style="margin-bottom:12px;">Faculty Advisor Verification / 指导教师审核 (${fas.length})</h3>
            <div class="table-wrap"><table>
              <tr><th>Reg#</th><th>Name / School</th><th>College / Employee No</th><th>Work Card Photo</th><th>Status</th><th>Action</th></tr>
              ${
                fas.length
                  ? fas
                      .map(
                        (d) => `
                      <tr>
                        <td>#${d.reg_no}</td>
                        <td><strong>${esc(d.name)}</strong><br/>${esc(d.school)}</td>
                        <td>${esc(d.fa_college)} · ${esc(d.employee_no)}</td>
                        <td>${d.work_card_photo ? `<a href="${esc(d.work_card_photo)}" target="_blank"><img src="${esc(d.work_card_photo)}" class="preview-img" style="max-height:72px;" /></a>` : '—'}</td>
                        <td><span class="badge ${d.fa_status === 'approved' ? 'badge-success' : d.fa_status === 'declined' ? 'badge-danger' : 'badge-warn'}">${esc(d.fa_status)}</span></td>
                        <td>
                          <div class="inline-row">
                            <button class="btn btn-success btn-sm rev-fa" data-uid="${d.user_id}" data-ok="true">${esc(i18n.t('common.approve'))}</button>
                            <button class="btn btn-danger btn-sm rev-fa" data-uid="${d.user_id}" data-ok="false">${esc(i18n.t('common.decline'))}</button>
                          </div>
                        </td>
                      </tr>`
                      )
                      .join('')
                  : `<tr><td colspan="6" style="text-align:center;color:var(--muted);">${esc(i18n.t('common.no_data'))}</td></tr>`
              }
            </table></div>
          </div>`
        : ''
    }
  `;

  body.querySelectorAll('.rev-int').forEach((b) => {
    b.addEventListener('click', async () => {
      await apiRequest(`/mgmt/delegates/${b.dataset.uid}/review-internal`, {
        method: 'POST',
        body: { approved: b.dataset.ok === 'true' },
      });
      toast('Internal review saved / 审核结果已保存', 'success');
      renderVerification(body, perms);
    });
  });

  body.querySelectorAll('.rev-fa').forEach((b) => {
    b.addEventListener('click', async () => {
      await apiRequest(`/mgmt/delegates/${b.dataset.uid}/review-fa`, {
        method: 'POST',
        body: { approved: b.dataset.ok === 'true' },
      });
      toast('Faculty advisor review saved / 审核结果已保存', 'success');
      renderVerification(body, perms);
    });
  });
}

async function renderRound1(body, state) {
  const res = await apiRequest(`/mgmt/delegates?dropped=false&sort_by=${sortBy}&sort_dir=${sortDir}`);
  const list = (res.delegates || []).filter(
    (d) => d.delegate_type !== 'observer' && d.delegate_type !== 'faculty_advisor'
  );
  const committees = state.committees || [];

  body.innerHTML = `
    <div class="card">
      <div class="card-header">
        <h3 class="card-title">Round 1 Committee Allocation / 一轮学测与委员会分配 (${list.length})</h3>
        <a class="btn btn-gold btn-sm" href="/api/mgmt/delegates/export?dropped=false">${esc(i18n.t('common.export_excel'))}</a>
      </div>
      <div class="table-wrap">
        <table>
          <tr>
            <th>Reg#</th>
            <th>Delegate</th>
            <th>Choices (1st / 2nd)</th>
            <th>Round 1 File</th>
            <th>Assigned Committee</th>
            <th>Review</th>
            <th>Action</th>
          </tr>
          ${list
            .map(
              (d) => `
              <tr>
                <td>#${d.reg_no}</td>
                <td><strong>${esc(d.name)}</strong><br/><span style="color:var(--muted);">${esc(d.school)} · ${esc(d.phone)}</span></td>
                <td>1: ${esc(d.first_choice_committee_name || '—')}<br/>2: ${esc(d.second_choice_committee_name || '—')}</td>
                <td>${d.round1_file_path ? `<a class="btn btn-outline btn-sm" href="${esc(d.round1_file_path)}" target="_blank">Download</a>` : '<span class="badge badge-warn">Not uploaded</span>'}</td>
                <td>${d.assigned_committee_name ? `<span class="badge badge-success">${esc(d.assigned_committee_name)}</span>` : '<span class="badge badge-warn">Unassigned</span>'}</td>
                <td style="max-width:220px;font-size:0.82rem;">${esc(d.round1_review || '—')}</td>
                <td><button class="btn btn-primary btn-sm alloc-comm" data-uid="${d.user_id}">Allocate / 分配委员会</button></td>
              </tr>`
            )
            .join('')}
        </table>
      </div>
    </div>
  `;

  body.querySelectorAll('.alloc-comm').forEach((btn) => {
    btn.addEventListener('click', () => {
      const d = list.find((x) => x.user_id === Number(btn.dataset.uid));
      const m = openModal(
        `Allocate Committee — ${d.name} (${d.school})`,
        `
        <p style="font-size:0.86rem;">Phone: ${esc(d.phone)} · Email: ${esc(d.email)}</p>
        ${d.round1_file_path ? `<p><a class="btn btn-outline btn-sm" href="${esc(d.round1_file_path)}" target="_blank">Download Round 1 Test</a></p>` : ''}
        <div class="form-group">
          <label>Assign Committee / 分配委员会</label>
          <select id="ac-cid">
            ${committees.map((c) => `<option value="${c.id}" ${(d.assigned_committee_id || d.first_choice_committee_id) === c.id ? 'selected' : ''}>${esc(c.name)}</option>`).join('')}
          </select>
        </div>
        <div class="form-group">
          <label>Academic Evaluation / 审阅意见</label>
          <textarea id="ac-rev">${esc(d.round1_review || '')}</textarea>
        </div>
        <button class="btn btn-primary" id="ac-submit">Confirm Allocation & Notify / 提交并通知代表</button>
        `
      );
      m.querySelector('#ac-submit').addEventListener('click', async () => {
        try {
          await apiRequest(`/mgmt/delegates/${d.user_id}/allocate-committee`, {
            method: 'POST',
            body: {
              committee_id: Number(m.querySelector('#ac-cid').value),
              review: m.querySelector('#ac-rev').value,
            },
          });
          closeModal();
          toast('Committee allocated & notification sent', 'success');
          renderRound1(body, state);
        } catch (err) {
          toast(err.message, 'error');
        }
      });
    });
  });
}

async function renderRound2(body, state) {
  const me = state.me;
  const committees = state.committees || [];
  const lockedCid = me.mgmt_role === 'dais' ? me.assigned_committee_id : null;
  const cid = lockedCid || Number(body.dataset.cid || (committees[0]?.id || 0));

  const qs = new URLSearchParams({
    dropped: 'false',
    priority_round2: String(r2Priority),
  });
  if (cid) qs.set('committee_id', String(cid));
  const res = await apiRequest(`/mgmt/delegates?${qs}`);
  const list = res.delegates || [];

  body.innerHTML = `
    <div class="card">
      <div class="card-header">
        <h3 class="card-title">Round 2 & Seat Allocation / 二轮学测与席位分配 (${list.length})</h3>
        <div class="inline-row">
          <select id="r2-cid-sel" ${lockedCid ? 'disabled' : ''} style="width:auto;">
            ${!lockedCid ? '<option value="0">All Committees / 全部委员会</option>' : ''}
            ${committees.map((c) => `<option value="${c.id}" ${cid === c.id ? 'selected' : ''}>${esc(c.name)} (${esc(c.round2_type)})</option>`).join('')}
          </select>
          <label style="font-size:0.84rem;"><input type="checkbox" id="r2-prio" ${r2Priority ? 'checked' : ''} /> Priority: Submitted R2 / Booked Interview</label>
          <a class="btn btn-gold btn-sm" href="/api/mgmt/delegates/export?dropped=false${cid ? `&committee_id=${cid}` : ''}">${esc(i18n.t('common.export_excel'))}</a>
        </div>
      </div>

      <div class="table-wrap">
        <table>
          <tr>
            <th>Reg#</th>
            <th>Delegate</th>
            <th>Committee (R2 Mode)</th>
            <th>R2 Submission / Interview Slots</th>
            <th>Assigned Seat</th>
            <th>Action</th>
          </tr>
          ${
            list.length
              ? list
                  .map(
                    (d) => `
                  <tr>
                    <td>#${d.reg_no}</td>
                    <td><strong>${esc(d.name)}</strong><br/><span style="color:var(--muted);">${esc(d.school)} · ${esc(d.phone)}</span></td>
                    <td>${esc(d.assigned_committee_name || '—')} <span class="badge badge-info">${esc(d.assigned_committee_round2_type || 'none')}</span></td>
                    <td>
                      ${d.round2_file_path ? `<a class="btn btn-outline btn-sm" href="${esc(d.round2_file_path)}" target="_blank">R2 File</a>` : ''}
                      ${(d.interview_slots || [])
                        .map(
                          (sl) =>
                            `<div style="margin:3px 0;font-size:0.8rem;">
                              ${esc(sl.start_time.replace('T', ' '))} → ${esc(sl.end_time.slice(11))}
                              <span class="badge ${sl.status === 'confirmed' ? 'badge-success' : 'badge-warn'}">${esc(sl.status)}</span>
                              ${sl.status !== 'confirmed' ? `<button class="btn btn-outline btn-sm confirm-slot" data-sid="${sl.id}" style="padding:2px 6px;">Confirm</button>` : ''}
                            </div>`
                        )
                        .join('')}
                    </td>
                    <td>${d.assigned_seat_label ? `<span class="badge badge-success">${esc(d.assigned_seat_label)}</span>` : '<span class="badge badge-warn">Pending</span>'}</td>
                    <td><button class="btn btn-primary btn-sm alloc-seat" data-uid="${d.user_id}" data-cid="${d.assigned_committee_id}">Assign Seat / 分配席位</button></td>
                  </tr>`
                  )
                  .join('')
              : `<tr><td colspan="6" style="text-align:center;color:var(--muted);">${esc(i18n.t('common.no_data'))}</td></tr>`
          }
        </table>
      </div>
    </div>
  `;

  body.querySelector('#r2-cid-sel').addEventListener('change', (e) => {
    body.dataset.cid = e.target.value;
    renderRound2(body, state);
  });
  body.querySelector('#r2-prio').addEventListener('change', (e) => {
    r2Priority = e.target.checked;
    renderRound2(body, state);
  });

  body.querySelectorAll('.confirm-slot').forEach((btn) => {
    btn.addEventListener('click', async () => {
      try {
        await apiRequest(`/mgmt/interviews/${btn.dataset.sid}/confirm`, { method: 'POST' });
        toast('Interview slot confirmed & delegate notified', 'success');
        renderRound2(body, state);
      } catch (err) {
        toast(err.message, 'error');
      }
    });
  });

  body.querySelectorAll('.alloc-seat').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const uid = Number(btn.dataset.uid);
      const targetCid = Number(btn.dataset.cid);
      const d = list.find((x) => x.user_id === uid);
      try {
        const seatRes = await apiRequest(`/mgmt/committees/${targetCid}/seats`);
        const seats = seatRes.seats || [];
        const availableSeats = seats.filter(
          (s) => s.role_type !== 'observer' && (!s.assigned_delegate_id || s.assigned_delegate_id === uid)
        );
        const m = openModal(
          `Assign Seat — ${d.name} (${d.assigned_committee_name})`,
          `
          <p style="font-size:0.86rem;">School: ${esc(d.school)} · Phone: ${esc(d.phone)}</p>
          <div class="form-group">
            <label>Select Seat / 选择席位</label>
            <select id="as-seat">
              ${availableSeats.map((s) => `<option value="${s.id}" ${d.assigned_seat_id === s.id ? 'selected' : ''}>${esc(s.seat_label)}</option>`).join('')}
              <option value="OBSERVER">观察员 / Observer (auto-converts role / 自动转为观察员)</option>
            </select>
          </div>
          <div class="form-group">
            <label>Interview / Written Evaluation / 审阅意见</label>
            <textarea id="as-rev">${esc(d.round2_review || '')}</textarea>
          </div>
          <button class="btn btn-primary" id="as-submit">Confirm Seat & Notify / 提交并通知代表</button>
          `
        );
        m.querySelector('#as-submit').addEventListener('click', async () => {
          try {
            const val = m.querySelector('#as-seat').value;
            const payload =
              val === 'OBSERVER'
                ? { assign_as_observer: true, review: m.querySelector('#as-rev').value }
                : { seat_id: Number(val), assign_as_observer: false, review: m.querySelector('#as-rev').value };
            await apiRequest(`/mgmt/delegates/${uid}/allocate-seat`, {
              method: 'POST',
              body: payload,
            });
            closeModal();
            toast('Seat assigned & delegate notified!', 'success');
            renderRound2(body, state);
          } catch (err) {
            toast(err.message, 'error');
          }
        });
      } catch (err) {
        toast(err.message, 'error');
      }
    });
  });
}

async function renderPayments(body, perms) {
  const res = await apiRequest('/mgmt/payments');
  const orders = res.orders || [];
  const refunds = res.refunds || [];

  body.innerHTML = `
    <div class="card">
      <h3 class="card-title" style="margin-bottom:12px;">Payment Orders / 代表缴费管理 (${orders.length})</h3>
      <div class="table-wrap">
        <table>
          <tr><th>Serial No</th><th>Payer / Team</th><th>Items</th><th>Total</th><th>Status</th><th>Action</th></tr>
          ${
            orders.length
              ? orders
                  .map(
                    (o) => `
                  <tr>
                    <td><code>${esc(o.serial_no)}</code><br/><span style="font-size:0.76rem;color:var(--muted);">${esc(o.created_at.slice(0, 16).replace('T', ' '))}</span></td>
                    <td><strong>${esc(o.delegate_name || o.team_name || '—')}</strong><br/><span style="font-size:0.8rem;color:var(--muted);">${esc(o.school || '')} ${o.team_name ? `(${esc(o.team_name)})` : ''}</span></td>
                    <td style="font-size:0.8rem;">${(o.items || []).map((it) => `${esc(it.delegate_name)}: ${esc(it.service_title || it.item_type)} ¥${Number(it.amount).toFixed(0)}`).join('<br/>')}</td>
                    <td><strong>¥${Number(o.total_amount).toFixed(2)}</strong></td>
                    <td><span class="badge ${o.status === 'paid' ? 'badge-success' : o.status === 'refunded' ? 'badge-danger' : 'badge-warn'}">${esc(o.status)}</span></td>
                    <td>
                      ${o.status === 'pending' && perms.has('verify_payment') ? `<button class="btn btn-success btn-sm verify-pay" data-oid="${o.id}">Confirm Paid / 确认缴费</button>` : '—'}
                    </td>
                  </tr>`
                  )
                  .join('')
              : `<tr><td colspan="6" style="text-align:center;color:var(--muted);">${esc(i18n.t('common.no_data'))}</td></tr>`
          }
        </table>
      </div>
    </div>

    <div class="card">
      <h3 class="card-title" style="margin-bottom:12px;">Refund Requests / 退费申请管理 (${refunds.length})</h3>
      <div class="table-wrap">
        <table>
          <tr><th>Refund No</th><th>Applicant</th><th>Amount</th><th>Method & Account</th><th>Status</th><th>Action</th></tr>
          ${
            refunds.length
              ? refunds
                  .map(
                    (r) => `
                  <tr>
                    <td><code>${esc(r.refund_no)}</code></td>
                    <td>${esc(r.delegate_name || r.team_name || '—')}</td>
                    <td>¥${Number(r.refund_amount).toFixed(2)} <span style="color:var(--muted);font-size:0.78rem;">(${Math.round(r.refund_ratio * 100)}% of ¥${Number(r.original_amount).toFixed(0)})</span></td>
                    <td style="font-size:0.8rem;">${esc(r.method)}<br/>${esc(r.alipay_account || `${r.bank_name} ${r.bank_account}`)}</td>
                    <td><span class="badge ${r.status === 'completed' ? 'badge-success' : 'badge-warn'}">${esc(r.status)}</span></td>
                    <td>
                      ${r.status === 'pending' && perms.has('process_refund') ? `<button class="btn btn-danger btn-sm verify-ref" data-rid="${r.id}">Confirm Refund / 确认退费</button>` : '—'}
                    </td>
                  </tr>`
                  )
                  .join('')
              : `<tr><td colspan="6" style="text-align:center;color:var(--muted);">${esc(i18n.t('common.no_data'))}</td></tr>`
          }
        </table>
      </div>
    </div>
  `;

  body.querySelectorAll('.verify-pay').forEach((b) => {
    b.addEventListener('click', async () => {
      await apiRequest(`/mgmt/orders/${b.dataset.oid}/verify`, { method: 'POST' });
      toast('Payment confirmed / 已确认缴费', 'success');
      renderPayments(body, perms);
    });
  });

  body.querySelectorAll('.verify-ref').forEach((b) => {
    b.addEventListener('click', async () => {
      await apiRequest(`/mgmt/refunds/${b.dataset.rid}/verify`, { method: 'POST' });
      toast('Refund confirmed / 已确认退费', 'success');
      renderPayments(body, perms);
    });
  });
}

async function renderSpecialRoster(body) {
  const res = await apiRequest('/mgmt/special-services');
  const list = res.enrollments || [];

  body.innerHTML = `
    <div class="card">
      <div class="card-header">
        <h3 class="card-title">Special Services Enrollment / 特殊服务名单 (${list.length})</h3>
        <a class="btn btn-gold btn-sm" href="/api/mgmt/special-services/export">${esc(i18n.t('common.export_excel'))}</a>
      </div>
      <div class="table-wrap">
        <table>
          <tr><th>Reg#</th><th>Delegate</th><th>School / Team</th><th>Phone</th><th>Service</th><th>Status</th><th>Action</th></tr>
          ${
            list.length
              ? list
                  .map(
                    (e) => `
                  <tr>
                    <td>#${e.reg_no}</td>
                    <td><strong>${esc(e.delegate_name)}</strong> (${esc(e.delegate_type)})</td>
                    <td>${esc(e.school)} ${e.team_name ? `/ ${esc(e.team_name)}` : ''}</td>
                    <td>${esc(e.phone)}</td>
                    <td>${esc(i18n.pick({ title_zh: e.service_title_zh, title_en: e.service_title_en }, 'title'))} (¥${Number(e.fee).toFixed(0)})</td>
                    <td><span class="badge ${e.status === 'enrolled' ? 'badge-success' : e.status === 'dropped' ? 'badge-danger' : 'badge-warn'}">${esc(e.status)}</span></td>
                    <td>${e.status !== 'dropped' ? `<button class="btn btn-danger btn-sm drop-sp" data-eid="${e.id}">Exit Service / 退出</button>` : '—'}</td>
                  </tr>`
                  )
                  .join('')
              : `<tr><td colspan="7" style="text-align:center;color:var(--muted);">${esc(i18n.t('common.no_data'))}</td></tr>`
          }
        </table>
      </div>
    </div>
  `;

  body.querySelectorAll('.drop-sp').forEach((b) => {
    b.addEventListener('click', async () => {
      if (!confirm('Remove delegate from this special service and initiate refund if paid?')) return;
      const res = await apiRequest(`/mgmt/special-services/${b.dataset.eid}/drop`, { method: 'POST' });
      toast(res.refund_initiated ? 'Removed & refund request auto-created' : 'Removed from special service', 'success');
      renderSpecialRoster(body);
    });
  });
}

async function renderSmsPanel(body, state) {
  const notifRes = await apiRequest('/mgmt/notifications');
  const logs = notifRes.notifications || [];
  const committees = state.committees || [];

  const templates = {
    payment_reminder: '【浙大模联】温馨提示：大会缴费即将截止，请尽快登录代表系统核对交易序列号并完成汇款。',
    travel: '【浙大模联】出行提醒：请妥善安排来杭行程，报到地点为浙江大学紫金港校区。',
    nearby_services: '【浙大模联】会场周边服务指南已上线，餐饮、交通与医疗信息请查看代表端首页。',
    feedback: '【浙大模联】感谢您的参会！诚邀您填写大会反馈问卷，帮助我们不断提升会议体验。',
    custom: '',
  };

  body.innerHTML = `
    <div class="card">
      <h3 class="card-title" style="margin-bottom:12px;">253 SMS Broadcast & Scheduled Reminders / 253 平台短信推送</h3>
      <div class="form-grid">
        <div class="form-group">
          <label>Message Template / 短信模板</label>
          <select id="sms-tpl">
            <option value="payment_reminder">Payment Deadline Reminder / 缴费期限提醒</option>
            <option value="travel">Travel Reminder / 出行提醒</option>
            <option value="nearby_services">Nearby Services / 附近服务提醒</option>
            <option value="feedback">Feedback Invitation / 反馈邀请</option>
            <option value="custom">Custom / 自定义</option>
          </select>
        </div>
        <div class="form-group">
          <label>Target Scope / 发送范围</label>
          <select id="sms-cid">
            <option value="">All Active Delegates / 全体有效代表</option>
            ${committees.map((c) => `<option value="${c.id}">${esc(c.name)}</option>`).join('')}
          </select>
        </div>
        <div class="form-group">
          <label>Schedule Send Time (optional / 定时发送留空则立即发送)</label>
          <input type="datetime-local" id="sms-sched" />
        </div>
        <div class="form-group full">
          <label>SMS Content / 短信内容</label>
          <textarea id="sms-msg">${esc(templates.payment_reminder)}</textarea>
        </div>
      </div>
      <button class="btn btn-primary" id="sms-send-btn">Send via 253 SMS Gateway / 发送短信</button>
    </div>

    <div class="card">
      <h3 class="card-title" style="margin-bottom:10px;">Recent Notifications Outbox / 短信与邮件发送记录 (${logs.length})</h3>
      <div class="table-wrap">
        <table>
          <tr><th>Channel</th><th>Recipient</th><th>Subject / Content</th><th>Status</th><th>Time</th></tr>
          ${logs
            .map(
              (n) => `
              <tr>
                <td><span class="badge ${n.channel === 'sms' ? 'badge-gold' : 'badge-info'}">${esc(n.channel)}</span></td>
                <td>${esc(n.recipient)}</td>
                <td style="font-size:0.82rem;"><strong>${esc(n.subject)}</strong><br/>${esc(n.content)}</td>
                <td><span class="badge badge-success">${esc(n.provider_status)}</span>${n.scheduled_for ? `<br/><span style="font-size:0.75rem;">@${esc(n.scheduled_for)}</span>` : ''}</td>
                <td style="font-size:0.78rem;">${esc(n.created_at.slice(0, 19).replace('T', ' '))}</td>
              </tr>`
            )
            .join('')}
        </table>
      </div>
    </div>
  `;

  body.querySelector('#sms-tpl').addEventListener('change', (e) => {
    const t = templates[e.target.value];
    if (t) body.querySelector('#sms-msg').value = t;
  });

  body.querySelector('#sms-send-btn').addEventListener('click', async () => {
    try {
      const cidVal = body.querySelector('#sms-cid').value;
      const res = await apiRequest('/mgmt/sms', {
        method: 'POST',
        body: {
          template_type: body.querySelector('#sms-tpl').value,
          message: body.querySelector('#sms-msg').value,
          scheduled_for: body.querySelector('#sms-sched').value || null,
          committee_id: cidVal ? Number(cidVal) : null,
        },
      });
      toast(`SMS dispatched to ${res.recipient_count} recipients (${res.provider_status})`, 'success');
      renderSmsPanel(body, state);
    } catch (err) {
      toast(err.message, 'error');
    }
  });
}
