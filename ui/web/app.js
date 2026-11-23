const BASE = 'http://127.0.0.1:8765';
const $ = (id) => document.getElementById(id);

async function api(path, options) {
  try {
    const res = await fetch(BASE + path, options);
    if (!res.ok) throw new Error(await res.text());
    return await res.json();
  } catch (e) {
    $('conn').textContent = '控制服务不可用';
    throw e;
  }
}

async function refresh() {
  try {
    const s = await api('/api/status');
    $('conn').textContent = '已连接';
    $('frontend').value = s.frontend || 'qti-aidl';
    $('backend').value = s.backend || 'bridge';
    $('status').textContent = JSON.stringify(s, null, 2);
  } catch (_) {}
}

$('apply').onclick = () => api('/api/config', {
  method: 'POST',
  headers: {'Content-Type': 'application/json'},
  body: JSON.stringify({frontend: $('frontend').value, backend: $('backend').value}),
}).then(refresh);

$('start').onclick = () => api('/api/bridge/start', {
  method: 'POST',
  headers: {'Content-Type': 'application/json'},
  body: JSON.stringify({server: $('server').value}),
}).then(refresh);

$('stop').onclick = () => api('/api/bridge/stop', {method: 'POST'}).then(refresh);

refresh();
setInterval(refresh, 3000);
