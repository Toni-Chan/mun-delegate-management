import { apiRequest, closeModal, esc, openModal, toast } from '../api.js';
import { i18n } from '../i18n.js';

export async function renderTeamView(root, state, onSessionChange) {
  root.innerHTML = `<div class="card">${esc(i18n.t('common.loading'))}</div>`;
  try {
    const data = await apiRequest('/team/dashboard');
    drawTeam(root, state, data, onSessionChange);
  } catch (err) {
    root.innerHTML = `<div class="notice-box danger">${esc(err.message)}</div>`;
  }
}

function drawTeam(root, state, data, onSessionChange) {
  const team = data.team;
  const members = data.members || [];
  const orders = data.orders || [];
  const specials = state.special_services || [];

  // SRS 3.6: First-time login must designate a registered delegate as leader
  if (team.needs_leader) {
    root.innerHTML = `
      <section class="hero">
        <h1>${esc(team.name)}</h1>
        <p>${esc(i18n.t('team.needs_leader'))}</p>
      </section>
      <div class="card">
        <h3 class="card-title" style="margin-bottom:12px;">${esc(i18n.t('team.search_delegate'))}</h3>
        <div class="inline-row" style="margin-bottom:12px;">
          <input type="text" id="init-leader-q" placeholder="Name or School / 姓名或学校" style="max-width:340px;" />
          <button class="btn btn-primary" id="init-leader-search">${esc(i18n.t('common.search'))}</button>
        </div>
        <div id="init-leader-results"></div>
      </div>
    `;
    const runSearch = async () => {
      const q = root.querySelector('#init-leader-q').value;
      const res = await apiRequest(`/team/search-delegates?q=${encodeURIComponent(q)}`);
      const wrap = root.querySelector('#init-leader-results');
      wrap.innerHTML = `
        <div class="table-wrap"><table>
          <tr><th>Reg#</th><th>Name</th><th>School</th><th>Type</th><th>Action</th></tr>
          ${(res.delegates || [])
            .map(
              (d) =>
                `<tr><td>#${d.reg_no}</td><td>${esc(d.name)}</td><td>${esc(d.school)}</td><td>${esc(d.delegate_type)}</td><td><button class="btn btn-gold btn-sm pick-leader" data-uid="${d.user_id}">${esc(i18n.t('team.set_leader'))}</button></td></tr>`
            )
            .join('')}
        </table></div>
      `;
      wrap.querySelectorAll('.pick-leader').forEach((btn) => {
        btn.addEventListener('click', async () => {
          try {
            await apiRequest('/team/assign-leader', {
              method: 'POST',
              body: { delegate_user_id: Number(btn.dataset.uid) },
            });
            toast('Team leader assigned / 领队指定成功', 'success');
            renderTeamView(root, state, onSessionChange);
          } catch (err) {
            toast(err.message, 'error');
          }
        });
      });
    };
    root.querySelector('#init-leader-search').addEventListener('click', runSearch);
    runSearch();
    return;
  }

  root.innerHTML = `
    <section class="hero">
      <div class="inline-row" style="justify-content:space-between;">
        <div>
          <h1>${esc(team.name)} <span class="badge badge-gold">Code: ${esc(team.join_code)}</span></h1>
          <p>${esc(team.public_email)} · Leader / 领队: <strong>${esc(team.leader_name || '—')}</strong> (${esc(team.leader_email || '')})</p>
        </div>
        <div class="inline-row">
          <button class="btn btn-gold btn-sm" id="btn-edit-team">${esc(i18n.t('team.edit_info'))}</button>
          <button class="btn btn-ghost btn-sm" id="btn-transfer-leader">${esc(i18n.t('team.transfer_leader'))}</button>
        </div>
      </div>
    </section>

    <div class="card">
      <div class="card-header">
        <h3 class="card-title">${esc(i18n.t('team.members'))} (${members.length})</h3>
        <div class="inline-row">
          <button class="btn btn-primary btn-sm" id="btn-add-members">${esc(i18n.t('team.add_members'))}</button>
          <button class="btn btn-outline btn-sm" id="btn-remove-members">${esc(i18n.t('team.remove_selected'))}</button>
          <button class="btn btn-danger btn-sm" id="btn-req-drop">${esc(i18n.t('team.req_drop'))}</button>
          <button class="btn btn-outline btn-sm" id="btn-req-sp-drop">${esc(i18n.t('team.req_special_drop'))}</button>
        </div>
      </div>
      <div class="table-wrap">
        <table>
          <tr>
            <th><input type="checkbox" id="team-check-all" /></th>
            <th>Reg#</th>
            <th>Name</th>
            <th>School</th>
            <th>Type</th>
            <th>Committee / Seat</th>
            <th>Special Services</th>
            <th>Status</th>
          </tr>
          ${
            members.length
              ? members
                  .map(
                    (m) => `
                  <tr>
                    <td><input type="checkbox" class="team-mem-cb" value="${m.user_id}" /></td>
                    <td>#${m.reg_no}</td>
                    <td><strong>${esc(m.name)}</strong> ${m.user_id === team.leader_user_id ? '<span class="badge badge-gold">Leader</span>' : ''}</td>
                    <td>${esc(m.school)}</td>
                    <td>${esc(m.delegate_type)}</td>
                    <td>${esc(m.assigned_committee || '—')} ${m.assigned_seat ? `/ ${esc(m.assigned_seat)}` : ''}</td>
                    <td>${(m.special_enrollments || []).map((s) => `<span class="badge badge-info">${esc(i18n.pick(s, 'title'))} (${esc(s.status)})</span>`).join(' ') || '—'}</td>
                    <td>
                      ${m.is_dropped ? '<span class="badge badge-danger">Dropped</span>' : m.drop_requested ? '<span class="badge badge-warn">Drop Requested</span>' : '<span class="badge badge-success">Active</span>'}
                    </td>
                  </tr>`
                  )
                  .join('')
              : `<tr><td colspan="8" style="text-align:center;color:var(--muted);">${esc(i18n.t('common.no_data'))}</td></tr>`
          }
        </table>
      </div>
    </div>

    <div class="card">
      <div class="card-header">
        <h3 class="card-title">${esc(i18n.t('team.batch_order'))}</h3>
        <button class="btn btn-primary btn-sm" id="btn-create-team-order">${esc(i18n.t('team.batch_order'))}</button>
      </div>
      <div class="table-wrap">
        <table>
          <tr><th>Member</th><th>Conf Fee</th><th>Hotel Nights</th><th>Special Services</th></tr>
          ${members
            .map((m) => {
              const canConf = m.can_pay_conference_fee !== false;
              const confSt = m.conference_fee_status || 'none';
              const activeSp = new Map();
              for (const it of m.order_items || []) {
                if (it.item_type === 'special_service' && it.service_id && it.status !== 'refunded') {
                  activeSp.set(it.service_id, it.status);
                }
              }
              return `
              <tr data-order-uid="${m.user_id}">
                <td><strong>${esc(m.name)}</strong> (#${m.reg_no})</td>
                <td>
                  <label style="${canConf ? '' : 'color:var(--muted);'}">
                    <input type="checkbox" class="to-conf" ${canConf ? '' : 'disabled'} />
                    ¥${Number(m.conference_fee).toFixed(2)}
                    ${!canConf ? `<span class="badge ${confSt === 'paid' ? 'badge-success' : 'badge-warn'}">${esc(confSt)}</span>` : ''}
                  </label>
                </td>
                <td><input type="number" class="to-nights" min="0" max="14" value="0" style="width:76px;" /> × ¥${Number(m.hotel_per_night).toFixed(0)}</td>
                <td>
                  ${specials
                    .map((s) => {
                      const spSt = activeSp.get(s.id);
                      const dis = Boolean(spSt);
                      return `<label style="margin-right:10px;font-weight:400;${dis ? 'color:var(--muted);' : ''}"><input type="checkbox" class="to-sp" value="${s.id}" ${dis ? 'disabled' : ''} /> ${esc(i18n.pick(s, 'title'))} (¥${Number(s.fee).toFixed(0)}) ${spSt ? `<span class="badge ${spSt === 'paid' ? 'badge-success' : 'badge-warn'}">${esc(spSt)}</span>` : ''}</label>`;
                    })
                    .join('')}
                </td>
              </tr>`;
            })
            .join('')}
        </table>
      </div>
      <div id="team-order-result" class="hidden" style="margin-top:12px;"></div>
    </div>

    <div class="grid-2">
      <div class="card">
        <h3 class="card-title" style="margin-bottom:10px;">Team Orders / 团队历史订单</h3>
        <div class="table-wrap">
          <table>
            <tr><th>Serial</th><th>Total</th><th>Status</th><th>Date</th></tr>
            ${
              orders.length
                ? orders
                    .map(
                      (o) =>
                        `<tr><td><code>${esc(o.serial_no)}</code></td><td>¥${Number(o.total_amount).toFixed(2)}</td><td><span class="badge ${o.status === 'paid' ? 'badge-success' : 'badge-warn'}">${esc(o.status)}</span></td><td>${esc(o.created_at.slice(0, 16).replace('T', ' '))}</td></tr>`
                    )
                    .join('')
                : `<tr><td colspan="4" style="text-align:center;color:var(--muted);">${esc(i18n.t('common.no_data'))}</td></tr>`
            }
          </table>
        </div>
      </div>

      <div class="card">
        <h3 class="card-title" style="margin-bottom:10px;">${esc(i18n.t('team.batch_refund'))}</h3>
        <div id="team-refund-items">
          ${renderPaidItemsForRefund(members)}
        </div>
        <div class="form-grid" style="margin-top:10px;">
          <div class="form-group">
            <label>${esc(i18n.t('del.refund.method'))}</label>
            <select id="tref-method">
              <option value="alipay">${esc(i18n.t('del.refund.alipay'))}</option>
              <option value="bank">${esc(i18n.t('del.refund.bank'))}</option>
              <option value="cash_onsite">${esc(i18n.t('del.refund.cash_onsite'))}</option>
            </select>
          </div>
          <div class="form-group">
            <label>Alipay / Bank Info / 账号信息</label>
            <input type="text" id="tref-account" placeholder="Alipay account or Bank Account" />
          </div>
          <div class="form-group full">
            <label>Bank Name (if bank transfer / 开户行)</label>
            <input type="text" id="tref-bank" />
          </div>
        </div>
        <button class="btn btn-danger btn-sm" id="btn-team-refund">${esc(i18n.t('del.refund.submit'))}</button>
      </div>
    </div>
  `;

  const selectedUids = () =>
    [...root.querySelectorAll('.team-mem-cb:checked')].map((el) => Number(el.value));

  root.querySelector('#team-check-all').addEventListener('change', (e) => {
    root.querySelectorAll('.team-mem-cb').forEach((cb) => {
      cb.checked = e.target.checked;
    });
  });

  // Edit team info
  root.querySelector('#btn-edit-team').addEventListener('click', () => {
    const body = openModal(
      i18n.t('team.edit_info'),
      `
      <div class="form-group"><label>${esc(i18n.t('team.name'))}</label><input type="text" id="et-name" value="${esc(team.name)}" /></div>
      <div class="form-group"><label>${esc(i18n.t('team.email'))}</label><input type="email" id="et-email" value="${esc(team.public_email)}" /></div>
      <div class="form-group"><label>${esc(i18n.t('team.join_code'))}</label><input type="text" id="et-code" maxlength="4" value="${esc(team.join_code)}" /></div>
      <div class="form-group"><label>New Password (optional / 新密码留空不变)</label><input type="password" id="et-pw" /></div>
      <button class="btn btn-primary" id="et-save">${esc(i18n.t('common.save'))}</button>
      `
    );
    body.querySelector('#et-save').addEventListener('click', async () => {
      try {
        await apiRequest('/team/info', {
          method: 'PUT',
          body: {
            name: body.querySelector('#et-name').value,
            public_email: body.querySelector('#et-email').value,
            join_code: body.querySelector('#et-code').value,
            password: body.querySelector('#et-pw').value || null,
          },
        });
        closeModal();
        toast('Team info updated & Organizing Committee notified', 'success');
        renderTeamView(root, state, onSessionChange);
      } catch (err) {
        toast(err.message, 'error');
      }
    });
  });

  // Search & Add members
  root.querySelector('#btn-add-members').addEventListener('click', () => {
    const body = openModal(
      i18n.t('team.add_members'),
      `
      <div class="inline-row" style="margin-bottom:10px;">
        <input type="text" id="addm-q" placeholder="Name or School / 姓名或学校" style="flex:1;" />
        <button class="btn btn-primary btn-sm" id="addm-go">${esc(i18n.t('common.search'))}</button>
      </div>
      <div id="addm-list"></div>
      <div style="margin-top:12px;"><button class="btn btn-success btn-sm" id="addm-submit">Add Selected / 添加所选代表</button></div>
      `
    );
    const search = async () => {
      const res = await apiRequest(`/team/search-delegates?q=${encodeURIComponent(body.querySelector('#addm-q').value)}`);
      body.querySelector('#addm-list').innerHTML = `
        <div class="table-wrap"><table>
          <tr><th></th><th>Reg#</th><th>Name</th><th>School</th><th>Current Team</th></tr>
          ${(res.delegates || [])
            .map(
              (d) =>
                `<tr><td><input type="checkbox" class="addm-cb" value="${d.user_id}" /></td><td>#${d.reg_no}</td><td>${esc(d.name)}</td><td>${esc(d.school)}</td><td>${esc(d.team_name || 'Individual')}</td></tr>`
            )
            .join('')}
        </table></div>`;
    };
    body.querySelector('#addm-go').addEventListener('click', search);
    body.querySelector('#addm-submit').addEventListener('click', async () => {
      try {
        const ids = [...body.querySelectorAll('.addm-cb:checked')].map((c) => Number(c.value));
        await apiRequest('/team/members/add', { method: 'POST', body: { delegate_user_ids: ids } });
        closeModal();
        toast('Members added / 代表已加入团队', 'success');
        renderTeamView(root, state, onSessionChange);
      } catch (err) {
        toast(err.message, 'error');
      }
    });
    search();
  });

  // Remove members (handles delete team warning when all selected)
  root.querySelector('#btn-remove-members').addEventListener('click', async () => {
    const ids = selectedUids();
    if (!ids.length) return toast('Select members first / 请先勾选代表', 'error');
    try {
      const res = await apiRequest('/team/members/remove', {
        method: 'POST',
        body: { delegate_user_ids: ids, confirm_delete_team: false },
      });
      if (res.requires_confirm_delete_team) {
        if (!confirm('Removing all members will DELETE the team permanently. Proceed? / 全选删除将同时解散并删除该团队，确认继续？')) {
          return;
        }
        await apiRequest('/team/members/remove', {
          method: 'POST',
          body: { delegate_user_ids: ids, confirm_delete_team: true },
        });
        toast('Team deleted / 团队已删除', 'success');
        onSessionChange();
        return;
      }
      toast('Selected members removed / 已移除所选成员', 'success');
      renderTeamView(root, state, onSessionChange);
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  // Transfer leader / dissolve team
  root.querySelector('#btn-transfer-leader').addEventListener('click', () => {
    const others = members.filter((m) => m.user_id !== team.leader_user_id);
    if (!others.length) {
      if (confirm('No other members remain. Stepping down will dissolve and delete this team. Confirm? / 团队已无其他成员，转移授权将解散团队，确认继续？')) {
        apiRequest('/team/transfer-leader', {
          method: 'POST',
          body: { confirm_dissolve: true },
        })
          .then(() => {
            toast('Team dissolved / 团队已解散', 'success');
            onSessionChange();
          })
          .catch((e) => toast(e.message, 'error'));
      }
      return;
    }
    const body = openModal(
      i18n.t('team.transfer_leader'),
      `
      <div class="form-group">
        <label>Select New Leader / 选择新领队</label>
        <select id="new-leader-sel">
          ${others.map((m) => `<option value="${m.user_id}">${esc(m.name)} (#${m.reg_no})</option>`).join('')}
        </select>
      </div>
      <button class="btn btn-danger" id="confirm-transfer">Confirm Transfer / 确认转移授权</button>
      `
    );
    body.querySelector('#confirm-transfer').addEventListener('click', async () => {
      try {
        await apiRequest('/team/transfer-leader', {
          method: 'POST',
          body: { new_leader_user_id: Number(body.querySelector('#new-leader-sel').value) },
        });
        closeModal();
        toast('Leadership transferred / 领队权限已转移', 'success');
        onSessionChange();
      } catch (err) {
        toast(err.message, 'error');
      }
    });
  });

  // Request drop
  root.querySelector('#btn-req-drop').addEventListener('click', async () => {
    const ids = selectedUids();
    if (!ids.length) return toast('Select members first', 'error');
    try {
      const res = await apiRequest('/team/drop-request', {
        method: 'POST',
        body: { delegate_user_ids: ids },
      });
      toast(res.message, 'success');
      renderTeamView(root, state, onSessionChange);
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  // Request special drop
  root.querySelector('#btn-req-sp-drop').addEventListener('click', () => {
    const ids = selectedUids();
    if (!ids.length) return toast('Select members first', 'error');
    const body = openModal(
      i18n.t('team.req_special_drop'),
      `
      <div class="form-group">
        <label>Special Service / 特殊服务</label>
        <select id="sp-drop-sel">
          ${specials.map((s) => `<option value="${s.id}">${esc(i18n.pick(s, 'title'))}</option>`).join('')}
        </select>
      </div>
      <button class="btn btn-danger" id="sp-drop-go">Submit Request / 提交申请</button>
      `
    );
    body.querySelector('#sp-drop-go').addEventListener('click', async () => {
      try {
        await apiRequest('/team/special-drop-request', {
          method: 'POST',
          body: {
            delegate_user_ids: ids,
            service_id: Number(body.querySelector('#sp-drop-sel').value),
          },
        });
        closeModal();
        toast('Special service exit request sent to Organizing Committee', 'success');
        renderTeamView(root, state, onSessionChange);
      } catch (err) {
        toast(err.message, 'error');
      }
    });
  });

  // Create combined team order
  root.querySelector('#btn-create-team-order').addEventListener('click', async () => {
    const rows = [...root.querySelectorAll('tr[data-order-uid]')];
    const items = [];
    for (const r of rows) {
      const uid = Number(r.dataset.orderUid);
      const confCb = r.querySelector('.to-conf');
      const payConf = !confCb.disabled && confCb.checked;
      const nights = Number(r.querySelector('.to-nights').value || 0);
      const spIds = [...r.querySelectorAll('.to-sp:checked:not(:disabled)')].map((c) => Number(c.value));
      if (payConf || nights > 0 || spIds.length > 0) {
        items.push({
          delegate_user_id: uid,
          pay_conference_fee: payConf,
          hotel_nights: nights,
          special_service_ids: spIds,
        });
      }
    }
    if (!items.length) return toast('Select at least one payable item', 'error');
    try {
      const res = await apiRequest('/team/orders', { method: 'POST', body: { items } });
      const box = root.querySelector('#team-order-result');
      box.classList.remove('hidden');
      box.innerHTML = `<div class="serial-box">${esc(res.serial_no)}</div><p style="font-weight:700;margin-top:8px;">Combined Total / 合计待支付: ¥${Number(res.total_amount).toFixed(2)}</p>`;
      toast('Team order created / 团队组合订单已生成', 'success');
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  // Team batch refund
  root.querySelector('#btn-team-refund').addEventListener('click', async () => {
    const ids = [...root.querySelectorAll('.tref-cb:checked')].map((c) => Number(c.value));
    if (!ids.length) return toast('Select paid items to refund', 'error');
    const method = root.querySelector('#tref-method').value;
    const acc = root.querySelector('#tref-account').value;
    try {
      const res = await apiRequest('/team/refunds', {
        method: 'POST',
        body: {
          order_item_ids: ids,
          method,
          alipay_account: method === 'alipay' ? acc : '',
          bank_account: method === 'bank' ? acc : '',
          bank_name: root.querySelector('#tref-bank').value,
        },
      });
      toast(`Team refund ${res.refund_no}: ¥${Number(res.refund_amount).toFixed(2)}`, 'success');
      renderTeamView(root, state, onSessionChange);
    } catch (err) {
      toast(err.message, 'error');
    }
  });
}

function renderPaidItemsForRefund(members) {
  const paid = [];
  for (const m of members) {
    for (const it of m.order_items || []) {
      if (it.status === 'paid') {
        paid.push({ ...it, member_name: m.name });
      }
    }
  }
  if (!paid.length) return `<p style="color:var(--muted);font-size:0.86rem;">No confirmed paid items yet.</p>`;
  return paid
    .map(
      (it) =>
        `<label style="display:block;font-size:0.86rem;margin-bottom:4px;"><input type="checkbox" class="tref-cb" value="${it.id}" /> ${esc(it.member_name)} · ${esc(it.item_type)} (¥${Number(it.amount).toFixed(2)})</label>`
    )
    .join('');
}
