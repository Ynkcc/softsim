/*
 * SoftSIM WebUI. Uses only the JS API shared by KernelSU and APatch:
 * global `ksu` object with exec(cmd, optionsJSON, callbackName), where the
 * manager calls window[callbackName](exitCode, stdout, stderr).
 *
 * This is the same bridge the official `kernelsu` npm package wraps, inlined
 * so the page needs no bundler/node_modules and works offline in webroot.
 * APatch lacks moduleInfo()/io()/pm(); this page avoids them.
 */
'use strict';

let cbSeq = 0;
function exec(command, options = {}) {
  return new Promise((resolve) => {
    const cbName = `softsim_cb_${Date.now()}_${cbSeq++}`;
    window[cbName] = (code, stdout, stderr) => {
      resolve({ errno: code, stdout: stdout || '', stderr: stderr || '' });
      try { delete window[cbName]; } catch (e) { window[cbName] = undefined; }
    };
    try { ksu.exec(command, JSON.stringify(options), cbName); }
    catch (e) { resolve({ errno: -1, stdout: '', stderr: String(e) }); }
  });
}
function toast(msg) { try { ksu.toast(String(msg)); } catch (e) {} }

const CLI = '/data/adb/modules/softsim/bin/softsim-cli';
const cli = (args) => exec(`${CLI} ${args}`);
const $ = (id) => document.getElementById(id);
const kv = (k, v) => `<span class="k">${k}</span><span class="v">${v}</span>`;

async function refreshStatus() {
  const r = await cli('status');
  if (r.errno !== 0 || !r.stdout.trim().startsWith('{')) {
    $('status').textContent = '读取失败：' + (r.stderr || r.stdout || `errno=${r.errno}`);
    $('badge').textContent = '错误'; $('badge').classList.add('off');
    return;
  }
  let s;
  try { s = JSON.parse(r.stdout); } catch (e) { $('status').textContent = 'JSON 错误：' + e; return; }
  $('ver').textContent = s.version || '';
  const b = s.bridge || {}, cs = s.card_server || {}, d = s.device || {}, c = s.config || {};
  const both = b.running && cs.running;
  $('badge').textContent = both ? '桥接运行中' : (cs.running || b.running ? '部分运行' : '未运行');
  $('badge').classList.toggle('off', !both);

  $('status').innerHTML = [
    kv('服务端', cs.running ? `运行 (pid ${cs.pid})` : '未运行'),
    kv('客户端', b.running ? `运行 (pid ${b.pid})` : '未运行'),
    kv('后端模式', c.backend || '-'),
    kv('前端接口', c.frontend || '-'),
    kv('服务地址', c.bridge_server || '-'),
    kv('SIM 状态', d.sim_state || '-'),
    kv('vsim.status', d.vsim_status === '' ? '(未设置)' : (d.vsim_status ?? '-')),
    kv('运营商', d.operator || '-'),
    kv('网络', d.network || '-'),
    kv('数据连接', d.data_state || '-'),
    kv('Zygisk', s.zygisk_so ? '已安装' : '未安装'),
  ].join('');

  $('BRIDGE_SERVER').value = c.bridge_server || '';
  $('SLOT').value = c.slot || '0';
  $('BACKEND').value = c.backend || 'bridge';
  $('FRONTEND').value = c.frontend || 'aidl';
}

async function loadAutostart() {
  const r = await cli('config get AUTOSTART');
  $('AUTOSTART').value = r.stdout.trim() === '1' ? '1' : '0';
}

async function loadVsimMode() {
  const r = await cli('vsim status');
  const m = (r.stdout.match(/(-?\d+)/) || [0, '0'])[1];
  $('VSIM_MODE').value = m;
}

async function run(args, ok) {
  toast('执行中…');
  const r = await cli(args);
  if (r.errno === 0) toast(ok);
  else toast('失败：' + (r.stderr || r.stdout || `errno=${r.errno}`));
  await refreshStatus();
}

$('refresh').onclick = refreshStatus;
$('server-apply').onclick = () => {
  const a = $('server-action').value;
  if (!a) { toast('请选择操作'); return; }
  return run(`server ${a}`, `server ${a} 完成`);
};
$('bridge-apply').onclick = () => {
  const a = $('bridge-action').value;
  if (!a) { toast('请选择操作'); return; }
  return run(`bridge ${a}`, `bridge ${a} 完成`);
};
$('onekey-start').onclick = async () => {
  await run('server start', '服务端已启动');
  await run('bridge start', '客户端已启动');
  await run('policy apply', '数据策略已应用');
};
$('onekey-stop').onclick = async () => {
  await run('bridge stop', '客户端已停止');
  await run('server stop', '服务端已停止');
};
$('policy-apply').onclick = () => run('policy apply', '数据策略已应用');
$('vsim-apply').onclick = () => run(`vsim mode ${$('VSIM_MODE').value}`, 'vSIM 模式已切换（约 1 秒生效）');

$('save-config').onclick = async () => {
  await cli(`config set BACKEND ${$('BACKEND').value}`);
  await cli(`config set FRONTEND ${$('FRONTEND').value}`);
  await cli(`config set BRIDGE_SERVER ${$('BRIDGE_SERVER').value.trim()}`);
  await cli(`config set SLOT ${$('SLOT').value.trim()}`);
  await cli(`config set AUTOSTART ${$('AUTOSTART').value}`);
  toast('配置已保存');
  await refreshStatus();
};

$('refresh-log').onclick = async () => {
  const r = await cli('log 80');
  $('log').textContent = r.stdout || r.stderr || '（无日志）';
};

(async () => {
  try { ksu.fullScreen && ksu.fullScreen(true); } catch (e) {}
  await refreshStatus();
  await loadAutostart();
  await loadVsimMode();
})();
