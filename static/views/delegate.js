import { apiRequest, esc, formatCountdown, toast, uploadFile } from '../api.js';
import { i18n } from '../i18n.js';

let activeTab = 'overview';

export async function renderDelegateView(root, state, onNavigate) {
  root.innerHTML = `<div class="card">${esc(i18n.t('common.loading'))}</div>`;
  try {
    const data = await apiRequest('/delegate/dashboard');
    drawDelegate(root, state, data, onNavigate);
  } catch (err) {
    root.innerHTML = `<div class="notice-box danger">${esc(err.message)}</div>`;
  }
}

function drawDelegate(root, state, data, onNavigate) {
  const p = data.profile;
  const conf = state.conference || {};
  const deadlines = conf.deadlines || {};
  const payMethods = conf.payment_methods || {};
  const specials = state.special_services || [];

  const statusKey = `del.status.${p.allocation_status}`;
  const isExempt = p.delegate_type === 'observer' || p.delegate_type === 'faculty_advisor';

  root.innerHTML = `
    <section class="hero">
      <div class="inline-row" style="justify-content:space-between;">
        <div>
          <h1>${esc(p.name)} <span class="badge badge-gold">#${p.reg_no} · ${esc(p.delegate_type)}</span></h1>
          <p>${esc(p.school)} · ${esc(p.email)} ${p.team_name ? `· ${esc(p.team_name)}` : ''}</p>
        </div>
        <div>
          ${
            p.is_team_leader
              ? `<button class="btn btn-gold" id="go-team-portal">${esc(i18n.t('nav.team'))}</button>`
              : ''
          }
        </div>
      </div>

      <div style="margin-top:14px;">
        <span class="badge ${p.allocation_status === 'seat_assigned' ? 'badge-success' : 'badge-gold'}" style="font-size:0.9rem;padding:5px 12px;">
          ${esc(i18n.t(statusKey))}
          ${p.assigned_committee_name ? ` — ${esc(p.assigned_committee_name)}` : ''}
          ${p.assigned_seat_label ? ` / ${esc(p.assigned_seat_label)}` : ''}
        </span>
      </div>

      <div class="countdown-grid">
        <div class="countdown-card">
          <div class="countdown-label">${esc(i18n.t('countdown.round1'))}</div>
          <div class="countdown-value">${esc(formatCountdown(deadlines.round1_deadline, i18n.t('countdown.ended')))}</div>
        </div>
        <div class="countdown-card">
          <div class="countdown-label">${esc(i18n.t('countdown.round2'))}</div>
          <div class="countdown-value">${esc(formatCountdown(deadlines.round2_deadline, i18n.t('countdown.ended')))}</div>
        </div>
        <div class="countdown-card">
          <div class="countdown-label">${esc(i18n.t('countdown.payment'))}</div>
          <div class="countdown-value">${esc(formatCountdown(deadlines.payment_deadline, i18n.t('countdown.ended')))}</div>
        </div>
        <div class="countdown-card">
          <div class="countdown-label">${esc(i18n.t('countdown.start'))}</div>
          <div class="countdown-value">${esc(formatCountdown(deadlines.conference_start, i18n.t('countdown.ended')))}</div>
        </div>
      </div>
    </section>

    <div class="tabs" id="del-tabs">
      ${[
        ['overview', 'del.tab.overview'],
        ['academic', 'del.tab.academic'],
        ['payment', 'del.tab.payment'],
        ['special', 'del.tab.special'],
      ]
        .map(
          ([id, key]) =>
            `<button class="tab-btn ${activeTab === id ? 'active' : ''}" data-tab="${id}">${esc(i18n.t(key))}</button>`
        )
        .join('')}
    </div>

    <div id="del-tab-body"></div>
  `;

  root.querySelector('#go-team-portal')?.addEventListener('click', () => onNavigate('team'));
  root.querySelectorAll('#del-tabs .tab-btn').forEach((btn) => {
    btn.addEventListener('click', () => {
      activeTab = btn.dataset.tab;
      drawDelegate(root, state, data, onNavigate);
    });
  });

  const body = root.querySelector('#del-tab-body');
  if (activeTab === 'overview') {
    renderOverviewTab(body, conf, p, () => renderDelegateView(root, state, onNavigate));
  } else if (activeTab === 'academic') {
    renderAcademicTab(body, data, isExempt, () => renderDelegateView(root, state, onNavigate));
  } else if (activeTab === 'payment') {
    renderPaymentTab(body, data, specials, payMethods, deadlines, () =>
      renderDelegateView(root, state, onNavigate)
    );
  } else if (activeTab === 'special') {
    renderSpecialTab(body, specials, data.special_enrollments || [], () => {
      activeTab = 'payment';
      drawDelegate(root, state, data, onNavigate);
    });
  }
}

function renderOverviewTab(container, conf, p, refresh) {
  const isInternal = p.delegate_type === 'internal';
  const isFa = p.delegate_type === 'faculty_advisor';
  const defaultProofType = isFa ? 'faculty_advisor' : 'internal';
  const currentPhoto = isFa ? p.work_card_photo : p.student_id_photo;
  const currentStatus = isFa ? p.fa_status : p.internal_status;

  container.innerHTML = `
    <div class="grid-2">
      <div class="card">
        <h3 class="card-title" style="margin-bottom:12px;">Profile / 个人信息</h3>
        <div class="table-wrap">
          <table>
            <tr><th>Reg #</th><td>#${p.reg_no}</td></tr>
            <tr><th>${esc(i18n.t('reg.name'))}</th><td>${esc(p.name)} (${esc(p.gender)})</td></tr>
            <tr><th>${esc(i18n.t('reg.school'))}</th><td>${esc(p.school)}</td></tr>
            <tr><th>${esc(i18n.t('reg.phone'))}</th><td>${esc(p.phone)}</td></tr>
            <tr><th>${esc(i18n.t('reg.id_card'))}</th><td>${p.id_card ? `<code>${esc(p.id_card)}</code> <span class="badge badge-info">${esc(p.id_type || 'china_id')}</span>` : '<span style="color:var(--muted);">Not required / 未采集</span>'}</td></tr>
            <tr><th>${esc(i18n.t('auth.email'))}</th><td>${esc(p.email)} ${p.pending_email ? `<span class="badge badge-warn">Pending: ${esc(p.pending_email)}</span>` : ''}</td></tr>
            <tr><th>${esc(i18n.t('reg.type'))}</th><td>${esc(p.delegate_type)} ${p.internal_status !== 'none' ? `<span class="badge badge-info">Internal: ${esc(p.internal_status)}</span>` : ''} ${p.fa_status !== 'none' ? `<span class="badge badge-info">FA: ${esc(p.fa_status)}</span>` : ''}</td></tr>
            <tr><th>1st / 2nd Choice</th><td>${esc(p.first_choice_committee_name || '—')} / ${esc(p.second_choice_committee_name || '—')}</td></tr>
          </table>
        </div>
        <div style="margin-top:14px;">
          <label style="font-size:0.84rem;font-weight:600;">Request Email Change (requires admin approval / 申请修改邮箱)</label>
          <div class="inline-row" style="margin-top:6px;">
            <input type="email" id="new-email-req" placeholder="new@example.edu.cn" style="flex:1;" />
            <button class="btn btn-outline btn-sm" id="btn-email-req">Submit / 提交</button>
          </div>
        </div>
      </div>

      <div class="card">
        <h3 class="card-title" style="margin-bottom:10px;">Proof of Identity Upload / 校内代表与指导教师身份证明</h3>
        <p style="font-size:0.86rem;color:var(--muted);margin-top:0;">
          Internal delegates (学生证/校园卡) and Faculty Advisors (教师工作证) can upload or update their identity verification photo here for organizing committee review.
        </p>
        ${
          currentPhoto
            ? `<div style="margin-bottom:10px;">
                <span class="badge ${currentStatus === 'approved' ? 'badge-success' : currentStatus === 'declined' ? 'badge-danger' : 'badge-warn'}">Current Status / 当前状态: ${esc(currentStatus)}</span>
                <div style="margin-top:8px;"><a href="${esc(currentPhoto)}" target="_blank"><img src="${esc(currentPhoto)}" class="preview-img" alt="Identity Proof" /></a></div>
              </div>`
            : `<div class="notice-box" style="margin-bottom:10px;">No proof of identity photo uploaded yet (尚未上传身份证明照片).</div>`
        }
        <div class="form-grid">
          <div class="form-group">
            <label>Verification Type / 认证类型</label>
            <select id="proof-type">
              <option value="internal" ${defaultProofType === 'internal' ? 'selected' : ''}>Internal Delegate (Student ID / 校内代表学生证)</option>
              <option value="faculty_advisor" ${defaultProofType === 'faculty_advisor' ? 'selected' : ''}>Faculty Advisor (Work Card / 指导教师工作证)</option>
            </select>
          </div>
          <div class="form-group">
            <label>College / 所属学院</label>
            <input type="text" id="proof-college" value="${esc(isFa ? p.fa_college : p.college)}" />
          </div>
          <div class="form-group ${isFa ? 'hidden' : ''}" id="proof-stu-g">
            <label>Student ID No / 学号</label>
            <input type="text" id="proof-stuno" value="${esc(p.student_no)}" />
          </div>
          <div class="form-group ${isFa ? 'hidden' : ''}" id="proof-yr-g">
            <label>Enrollment Year / 入学年份</label>
            <input type="text" id="proof-year" value="${esc(p.enrollment_year)}" placeholder="2024" />
          </div>
          <div class="form-group ${isFa ? '' : 'hidden'}" id="proof-emp-g">
            <label>Employee ID No / 工号</label>
            <input type="text" id="proof-empno" value="${esc(p.employee_no)}" />
          </div>
          <div class="form-group full">
            <label>Upload ID Photo (≤5MB, JPG/PNG) / 上传证件照片 *</label>
            <input type="file" id="proof-file" accept="image/*" />
          </div>
        </div>
        <button class="btn btn-primary btn-sm" id="btn-upload-proof">Upload Proof of Identity / 提交审核</button>
      </div>
    </div>

    <div class="card">
      <h3 class="card-title" style="margin-bottom:10px;">Conference Overview & Guide / 会议信息与指引</h3>
      <p>${esc(i18n.pick(conf, 'overview'))}</p>
      <div class="notice-box gold" style="margin-bottom:0;">${esc(i18n.pick(conf, 'guide'))}</div>
    </div>
  `;

  const pTypeSel = container.querySelector('#proof-type');
  pTypeSel.addEventListener('change', () => {
    const fa = pTypeSel.value === 'faculty_advisor';
    container.querySelector('#proof-stu-g').classList.toggle('hidden', fa);
    container.querySelector('#proof-yr-g').classList.toggle('hidden', fa);
    container.querySelector('#proof-emp-g').classList.toggle('hidden', !fa);
  });

  container.querySelector('#btn-upload-proof').addEventListener('click', async () => {
    try {
      const file = container.querySelector('#proof-file').files[0];
      if (!file) return toast('Please choose an image file first / 请先选择证件图片', 'error');
      const cat = pTypeSel.value === 'faculty_advisor' ? 'work_cards' : 'student_ids';
      const up = await uploadFile(cat, file);
      const res = await apiRequest('/delegate/identity-proof', {
        method: 'POST',
        body: {
          proof_type: pTypeSel.value,
          photo_url: up.url,
          college: container.querySelector('#proof-college').value,
          student_no: container.querySelector('#proof-stuno').value,
          enrollment_year: container.querySelector('#proof-year').value,
          employee_no: container.querySelector('#proof-empno').value,
        },
      });
      toast(res.message, 'success');
      refresh();
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  container.querySelector('#btn-email-req').addEventListener('click', async () => {
    try {
      const val = container.querySelector('#new-email-req').value;
      const res = await apiRequest('/delegate/email-change', {
        method: 'POST',
        body: { new_email: val },
      });
      toast(res.message, 'success');
      refresh();
    } catch (err) {
      toast(err.message, 'error');
    }
  });
}

function renderAcademicTab(container, data, isExempt, refresh) {
  const p = data.profile;
  if (isExempt) {
    container.innerHTML = `<div class="notice-box gold">${esc(i18n.t('del.status.observer_exempt'))}</div>`;
    return;
  }

  const r1Prompt = p.assigned_committee_round1_prompt || data.first_choice_round1_prompt;
  const r2Type = p.assigned_committee_round2_type || 'none';
  const slots = data.interview_slots || [];

  let round2Html = `<p style="color:var(--muted);">Waiting for committee allocation... / 等待第一轮委员会分配结果。</p>`;
  if (p.assigned_committee_id) {
    if (r2Type === 'none') {
      round2Html = `<div class="notice-box">No Round 2 test is required for <strong>${esc(p.assigned_committee_name)}</strong>. The Dais will assign your seat directly.</div>`;
    } else if (r2Type === 'written') {
      round2Html = `
        <p>Committee / 委员会: <strong>${esc(p.assigned_committee_name)}</strong> (Written Test / 笔试)</p>
        ${p.assigned_committee_round2_prompt ? `<p><a class="btn btn-outline btn-sm" href="${esc(p.assigned_committee_round2_prompt)}" target="_blank">${esc(i18n.t('del.download_prompt'))}</a></p>` : ''}
        ${p.round2_file_path ? `<div class="notice-box">Submitted / 已提交: <a href="${esc(p.round2_file_path)}" target="_blank">Download / 查看文件</a> (${esc(p.round2_submitted_at || '')})</div>` : ''}
        <div class="inline-row">
          <input type="file" id="r2-file" />
          <button class="btn btn-primary btn-sm" id="r2-upload-btn">${esc(i18n.t('del.upload_response'))}</button>
        </div>
      `;
    } else if (r2Type === 'interview') {
      round2Html = `
        <p>Committee / 委员会: <strong>${esc(p.assigned_committee_name)}</strong> (Interview / 面试)</p>
        <p style="font-size:0.86rem;color:var(--muted);">${esc(i18n.t('del.interview_title'))}</p>
        ${
          slots.length
            ? `<div class="table-wrap" style="margin-bottom:12px;"><table>
                <tr><th>#</th><th>Start</th><th>End</th><th>Status</th></tr>
                ${slots
                  .map(
                    (s) =>
                      `<tr><td>#${s.slot_index}</td><td>${esc(s.start_time.replace('T', ' '))}</td><td>${esc(s.end_time.replace('T', ' '))}</td><td><span class="badge ${s.status === 'confirmed' ? 'badge-success' : 'badge-info'}">${esc(s.status)}</span></td></tr>`
                  )
                  .join('')}
              </table></div>`
            : ''
        }
        <div id="slot-rows">
          ${[0, 1, 2]
            .map(
              (i) => `
            <div class="inline-row" style="margin-bottom:8px;">
              <span style="min-width:56px;">Slot ${i + 1}:</span>
              <input type="datetime-local" step="900" class="slot-start" style="max-width:210px;" />
              <span>→</span>
              <input type="datetime-local" step="900" class="slot-end" style="max-width:210px;" />
            </div>`
            )
            .join('')}
        </div>
        <button class="btn btn-primary btn-sm" id="submit-interview-btn">${esc(i18n.t('del.submit_slots'))}</button>
      `;
    }
  }

  container.innerHTML = `
    <div class="grid-2">
      <div class="card">
        <h3 class="card-title" style="margin-bottom:12px;">${esc(i18n.t('del.round1_title'))}</h3>
        ${r1Prompt ? `<p><a class="btn btn-outline btn-sm" href="${esc(r1Prompt)}" target="_blank">${esc(i18n.t('del.download_prompt'))}</a></p>` : '<p style="color:var(--muted);font-size:0.86rem;">No Round 1 prompt file uploaded yet.</p>'}
        ${p.round1_file_path ? `<div class="notice-box">Submitted / 已提交: <a href="${esc(p.round1_file_path)}" target="_blank">Download / 查看文件</a> (${esc(p.round1_submitted_at || '')})</div>` : ''}
        <div class="inline-row" style="margin-bottom:12px;">
          <input type="file" id="r1-file" />
          <button class="btn btn-primary btn-sm" id="r1-upload-btn">${esc(i18n.t('del.upload_response'))}</button>
        </div>
        ${p.assigned_committee_name ? `<div class="notice-box gold"><strong>Assigned Committee / 已分配委员会：</strong>${esc(p.assigned_committee_name)}<br/><strong>Review / 学术评价：</strong>${esc(p.round1_review || '—')}</div>` : ''}
      </div>

      <div class="card">
        <h3 class="card-title" style="margin-bottom:12px;">${esc(i18n.t('del.round2_title'))}</h3>
        ${round2Html}
        ${p.assigned_seat_label ? `<div class="notice-box gold" style="margin-top:12px;"><strong>Assigned Seat / 已分配席位：</strong>${esc(p.assigned_seat_label)}<br/><strong>Review / 审阅意见：</strong>${esc(p.round2_review || '—')}</div>` : ''}
      </div>
    </div>
  `;

  container.querySelector('#r1-upload-btn')?.addEventListener('click', async () => {
    try {
      const f = container.querySelector('#r1-file').files[0];
      const up = await uploadFile('round1', f);
      await apiRequest('/delegate/round1', { method: 'POST', body: { file_url: up.url } });
      toast('Round 1 submitted / 第一轮学测提交成功', 'success');
      refresh();
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  container.querySelector('#r2-upload-btn')?.addEventListener('click', async () => {
    try {
      const f = container.querySelector('#r2-file').files[0];
      const up = await uploadFile('round2', f);
      await apiRequest('/delegate/round2', { method: 'POST', body: { file_url: up.url } });
      toast('Round 2 submitted / 第二轮学测提交成功', 'success');
      refresh();
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  container.querySelector('#submit-interview-btn')?.addEventListener('click', async () => {
    try {
      const starts = [...container.querySelectorAll('.slot-start')];
      const ends = [...container.querySelectorAll('.slot-end')];
      const payloadSlots = [];
      for (let i = 0; i < starts.length; i++) {
        if (starts[i].value && ends[i].value) {
          payloadSlots.push({ start_time: starts[i].value, end_time: ends[i].value });
        }
      }
      const res = await apiRequest('/delegate/interview', {
        method: 'POST',
        body: { slots: payloadSlots },
      });
      toast(res.message, 'success');
      refresh();
    } catch (err) {
      toast(err.message, 'error');
    }
  });
}

function renderPaymentTab(container, data, specials, payMethods, deadlines, refresh) {
  const fees = data.my_fees || {};
  const items = data.order_items || [];
  const refunds = data.refunds || [];
  const paidItems = items.filter((i) => i.status === 'paid');
  const canPayConf = fees.can_pay_conference_fee !== false;
  const confStatus = fees.conference_fee_status || 'none';
  const activeServiceStatus = new Map();
  for (const it of items) {
    if (it.item_type === 'special_service' && it.service_id && it.status !== 'refunded') {
      activeServiceStatus.set(it.service_id, it.status);
    }
  }

  container.innerHTML = `
    <div class="grid-2">
      <div class="card">
        <h3 class="card-title" style="margin-bottom:12px;">${esc(i18n.t('del.pay.select_items'))}</h3>
        <div class="form-group">
          <label style="${canPayConf ? '' : 'color:var(--muted);'}">
            <input type="checkbox" id="pay-conf" ${canPayConf ? 'checked' : 'disabled'} />
            ${esc(i18n.t('del.pay.conf_fee'))}: <strong>¥${Number(fees.conference_fee || 0).toFixed(2)}</strong>
            ${!canPayConf ? `<span class="badge ${confStatus === 'paid' ? 'badge-success' : 'badge-warn'}">${esc(confStatus)}</span>` : ''}
          </label>
          ${!canPayConf ? `<span style="font-size:0.8rem;color:var(--muted);">${esc(i18n.t('del.pay.conf_already_covered'))}</span>` : ''}
        </div>
        <div class="form-group">
          <label>${esc(i18n.t('del.pay.hotel'))} (¥${Number(fees.hotel_per_night || 0).toFixed(2)} / night)</label>
          <input type="number" id="pay-hotel-nights" min="0" max="14" value="0" style="max-width:160px;" />
        </div>
        <div class="form-group">
          <label>${esc(i18n.t('del.pay.special'))}</label>
          ${specials
            .map((s) => {
              const st = activeServiceStatus.get(s.id);
              const disabled = Boolean(st);
              return `<label style="font-weight:400;${disabled ? 'color:var(--muted);' : ''}"><input type="checkbox" class="pay-sp-cb" value="${s.id}" ${disabled ? 'disabled' : ''} /> ${esc(i18n.pick(s, 'title'))} (¥${Number(s.fee).toFixed(2)}) ${st ? `<span class="badge ${st === 'paid' ? 'badge-success' : 'badge-warn'}">${esc(st)}</span>` : ''}</label>`;
            })
            .join('')}
        </div>
        <button class="btn btn-primary" id="gen-order-btn">${esc(i18n.t('del.pay.generate_order'))}</button>

        <div id="latest-order-box" class="hidden" style="margin-top:16px;">
          <div class="serial-box" id="latest-serial"></div>
          <p style="margin:8px 0;font-weight:600;" id="latest-total"></p>
          <div class="notice-box gold">${esc(i18n.t('del.pay.memo_tip'))}</div>
        </div>
      </div>

      <div class="card">
        <h3 class="card-title" style="margin-bottom:12px;">Payment Channels / 汇款与收款信息</h3>
        <p><strong>Alipay / 支付宝：</strong> ${esc(payMethods.alipay_name)} (${esc(payMethods.alipay_email)})</p>
        ${
          payMethods.alipay_qr_path
            ? `<img src="${esc(payMethods.alipay_qr_path)}" class="preview-img" alt="Alipay QR" />`
            : `<div class="notice-box">Alipay QR Code placeholder — admin can upload official QR image in Conference Settings.</div>`
        }
        <p style="margin-top:10px;"><strong>Bank Transfer / 银行汇款：</strong><br/>
          ${esc(payMethods.bank_name)} · ${esc(payMethods.bank_card_no)} (${esc(payMethods.bank_holder)})</p>
        <p><strong>Cash Mail / 现金邮寄：</strong><br/>
          ${esc(payMethods.cash_address)} · ${esc(payMethods.cash_recipient)} (${esc(payMethods.cash_postal_code)})</p>
      </div>
    </div>

    <div class="card">
      <h3 class="card-title" style="margin-bottom:12px;">My Order Items / 我的订单记录</h3>
      <div class="table-wrap">
        <table>
          <tr><th>Serial No</th><th>Item</th><th>Amount</th><th>Status</th><th>Date</th></tr>
          ${
            items.length
              ? items
                  .map(
                    (it) => `
                  <tr>
                    <td><code>${esc(it.serial_no)}</code></td>
                    <td>${esc(it.item_type === 'special_service' ? (it.service_title_zh || 'Special') : it.item_type)} ${it.nights ? `(${it.nights} nights)` : ''}</td>
                    <td>¥${Number(it.amount).toFixed(2)}</td>
                    <td><span class="badge ${it.status === 'paid' ? 'badge-success' : it.status === 'refunded' ? 'badge-danger' : 'badge-warn'}">${esc(it.status)}</span></td>
                    <td>${esc(it.created_at.slice(0, 16).replace('T', ' '))}</td>
                  </tr>`
                  )
                  .join('')
              : `<tr><td colspan="5" style="text-align:center;color:var(--muted);">${esc(i18n.t('common.no_data'))}</td></tr>`
          }
        </table>
      </div>
    </div>

    <div class="card">
      <h3 class="card-title" style="margin-bottom:10px;">${esc(i18n.t('del.refund.title'))}</h3>
      <div class="notice-box">
        100% Refund Cutoff / 退全款截止: <strong>${esc((deadlines.full_refund_deadline || '').replace('T', ' '))}</strong> ·
        50% Refund Cutoff / 退半款截止: <strong>${esc((deadlines.half_refund_deadline || '').replace('T', ' '))}</strong>
      </div>
      ${
        paidItems.length
          ? `
          <div class="form-group">
            <label>Select Paid Items to Refund / 选择退费项目</label>
            ${paidItems
              .map(
                (it) =>
                  `<label style="font-weight:400;"><input type="checkbox" class="ref-item-cb" value="${it.id}" /> ${esc(it.serial_no)} — ${esc(it.item_type)} (¥${Number(it.amount).toFixed(2)})</label>`
              )
              .join('')}
          </div>
          <div class="form-grid">
            <div class="form-group">
              <label>${esc(i18n.t('del.refund.method'))}</label>
              <select id="ref-method">
                <option value="alipay">${esc(i18n.t('del.refund.alipay'))}</option>
                <option value="bank">${esc(i18n.t('del.refund.bank'))}</option>
                <option value="cash_onsite">${esc(i18n.t('del.refund.cash_onsite'))}</option>
              </select>
            </div>
            <div class="form-group" id="ref-alipay-g">
              <label>Alipay Account / 支付宝账号</label>
              <input type="text" id="ref-alipay" />
            </div>
            <div class="form-group hidden" id="ref-bank-g">
              <label>Bank Name / 开户行</label>
              <input type="text" id="ref-bank-name" />
            </div>
            <div class="form-group hidden" id="ref-bank-acc-g">
              <label>Bank Account / 银行账号</label>
              <input type="text" id="ref-bank-acc" />
            </div>
          </div>
          <button class="btn btn-danger btn-sm" id="submit-refund-btn">${esc(i18n.t('del.refund.submit'))}</button>
        `
          : `<p style="color:var(--muted);">No confirmed paid items eligible for refund yet.</p>`
      }

      ${
        refunds.length
          ? `<div class="table-wrap" style="margin-top:14px;"><table>
              <tr><th>Refund No</th><th>Original</th><th>Ratio</th><th>Refund Amt</th><th>Method</th><th>Status</th></tr>
              ${refunds
                .map(
                  (r) =>
                    `<tr><td><code>${esc(r.refund_no)}</code></td><td>¥${Number(r.original_amount).toFixed(2)}</td><td>${Math.round(r.refund_ratio * 100)}%</td><td><strong>¥${Number(r.refund_amount).toFixed(2)}</strong></td><td>${esc(r.method)}</td><td><span class="badge ${r.status === 'completed' ? 'badge-success' : 'badge-warn'}">${esc(r.status)}</span></td></tr>`
                )
                .join('')}
            </table></div>`
          : ''
      }
    </div>
  `;

  container.querySelector('#gen-order-btn').addEventListener('click', async () => {
    try {
      const spIds = [...container.querySelectorAll('.pay-sp-cb:checked')].map((el) =>
        Number(el.value)
      );
      const payConfEl = container.querySelector('#pay-conf');
      const res = await apiRequest('/delegate/orders', {
        method: 'POST',
        body: {
          pay_conference_fee: !payConfEl.disabled && payConfEl.checked,
          hotel_nights: Number(container.querySelector('#pay-hotel-nights').value || 0),
          special_service_ids: spIds,
        },
      });
      container.querySelector('#latest-order-box').classList.remove('hidden');
      container.querySelector('#latest-serial').textContent = res.serial_no;
      container.querySelector('#latest-total').textContent = `Amount Due / 待支付金额: ¥${Number(res.total_amount).toFixed(2)}`;
      toast(res.message, 'success');
      setTimeout(refresh, 1800);
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  const methodSel = container.querySelector('#ref-method');
  if (methodSel) {
    methodSel.addEventListener('change', () => {
      const m = methodSel.value;
      container.querySelector('#ref-alipay-g').classList.toggle('hidden', m !== 'alipay');
      container.querySelector('#ref-bank-g').classList.toggle('hidden', m !== 'bank');
      container.querySelector('#ref-bank-acc-g').classList.toggle('hidden', m !== 'bank');
    });

    container.querySelector('#submit-refund-btn').addEventListener('click', async () => {
      try {
        const ids = [...container.querySelectorAll('.ref-item-cb:checked')].map((el) =>
          Number(el.value)
        );
        const res = await apiRequest('/delegate/refunds', {
          method: 'POST',
          body: {
            order_item_ids: ids,
            method: methodSel.value,
            alipay_account: container.querySelector('#ref-alipay')?.value || '',
            bank_name: container.querySelector('#ref-bank-name')?.value || '',
            bank_account: container.querySelector('#ref-bank-acc')?.value || '',
          },
        });
        toast(`Refund ${res.refund_no} submitted: ¥${Number(res.refund_amount).toFixed(2)} (${Math.round(res.refund_ratio * 100)}%)`, 'success');
        refresh();
      } catch (err) {
        toast(err.message, 'error');
      }
    });
  }
}

function renderSpecialTab(container, specials, enrollments, onGoPay) {
  const enrollMap = new Map(enrollments.map((e) => [e.service_id, e.status]));
  container.innerHTML = `
    <div class="grid-2">
      ${specials
        .map((s) => {
          const st = enrollMap.get(s.id);
          return `
            <div class="card">
              <div class="card-header">
                <h3 class="card-title">${esc(i18n.pick(s, 'title'))}</h3>
                <span class="badge badge-gold">¥${Number(s.fee).toFixed(2)}</span>
              </div>
              <p>${esc(i18n.pick(s, 'description'))}</p>
              ${s.media_url ? `<p><a href="${esc(s.media_url)}" target="_blank">Media / 图片或视频链接</a></p>` : ''}
              <div class="inline-row">
                ${st ? `<span class="badge ${st === 'enrolled' ? 'badge-success' : 'badge-warn'}">${esc(st)}</span>` : ''}
                <button class="btn btn-primary btn-sm go-pay-sp">Enroll via Payment / 前往缴费报名</button>
              </div>
            </div>`;
        })
        .join('')}
    </div>
  `;
  container.querySelectorAll('.go-pay-sp').forEach((b) => b.addEventListener('click', onGoPay));
}
