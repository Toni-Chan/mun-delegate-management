const MAX_FILE_BYTES = 5 * 1024 * 1024;
const MAX_TEMPLATE_BYTES = 25 * 1024 * 1024;

export async function apiRequest(path, options = {}) {
  const { method = 'GET', body, isMultipart = false } = options;
  const headers = {};
  let reqBody = body;

  if (body !== undefined && !isMultipart) {
    headers['Content-Type'] = 'application/json';
    reqBody = JSON.stringify(body);
  }

  const res = await fetch(`/api${path}`, {
    method,
    headers,
    body: reqBody,
    credentials: 'same-origin',
  });

  const contentType = res.headers.get('content-type') || '';
  const data = contentType.includes('application/json') ? await res.json() : await res.text();

  if (!res.ok) {
    const msg =
      (data && data.error && data.error.message) ||
      (typeof data === 'string' && data) ||
      `HTTP ${res.status}`;
    throw new Error(msg);
  }
  return data;
}

export async function uploadFile(category, file) {
  if (!file) throw new Error('No file selected');
  if (file.size > MAX_FILE_BYTES) {
    throw new Error('File exceeds 5MB limit (单个文件不能超过 5MB)');
  }
  const fd = new FormData();
  fd.append('file', file);
  return apiRequest(`/uploads/${encodeURIComponent(category)}`, {
    method: 'POST',
    body: fd,
    isMultipart: true,
  });
}

export async function uploadExcel(path, file) {
  if (!file) throw new Error('No file selected');
  if (file.size > MAX_FILE_BYTES) {
    throw new Error('File exceeds 5MB limit (单个文件不能超过 5MB)');
  }
  const fd = new FormData();
  fd.append('file', file);
  return apiRequest(path, {
    method: 'POST',
    body: fd,
    isMultipart: true,
  });
}

export async function uploadTemplate(path, file) {
  if (!file) throw new Error('No template file selected');
  if (file.size > MAX_TEMPLATE_BYTES) {
    throw new Error('Template exceeds 25MB limit (模板文件不能超过 25MB)');
  }
  const fd = new FormData();
  fd.append('file', file);
  return apiRequest(path, {
    method: 'POST',
    body: fd,
    isMultipart: true,
  });
}

export function esc(str) {
  return String(str ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;');
}

export function toast(msg, type = 'info') {
  const container = document.getElementById('toast-container');
  const el = document.createElement('div');
  el.className = `toast ${type}`;
  el.textContent = msg;
  container.appendChild(el);
  setTimeout(() => el.remove(), 4200);
}

export function openModal(title, htmlContent, options = {}) {
  document.getElementById('modal-title').textContent = title;
  const card = document.querySelector('#modal-backdrop .modal-card');
  if (card) card.classList.toggle('modal-wide', Boolean(options.wide));
  const body = document.getElementById('modal-body');
  body.innerHTML = htmlContent;
  document.getElementById('modal-backdrop').classList.remove('hidden');
  return body;
}

export function closeModal() {
  document.getElementById('modal-backdrop').classList.add('hidden');
}

export function formatCountdown(isoStr, endedLabel) {
  if (!isoStr) return '—';
  const target = new Date(isoStr.includes('T') ? isoStr : isoStr.replace(' ', 'T'));
  if (Number.isNaN(target.getTime())) return isoStr;
  const diffMs = target.getTime() - Date.now();
  if (diffMs <= 0) return endedLabel;
  const mins = Math.floor(diffMs / 60000);
  const days = Math.floor(mins / 1440);
  const hrs = Math.floor((mins % 1440) / 60);
  const remMins = mins % 60;
  return `${days}d ${hrs}h ${remMins}m`;
}
