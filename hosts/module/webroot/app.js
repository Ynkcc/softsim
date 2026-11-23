/*
 * SoftSIM WebUI.
 *
 * Uses only the JS API shared by KernelSU and APatch managers. Both inject a
 * global object named `ksu` via addJavascriptInterface, exposing:
 *   ksu.exec(cmd: string, optionsJSON: string, callbackName: string) -> void
 * The manager invokes window[callbackName](exitCode, stdout, stderr).
 *
 * This is the same bridge the official `kernelsu` npm package wraps
 * (its exec() calls: ksu.exec(command, JSON.stringify(options), cbName)).
 * We inline it here so the page needs no bundler / node_modules and works
 * offline inside the module's webroot.
 *
 * NOTE: APatch does NOT expose ksu.moduleInfo()/ksu.io()/ksu.pm(); this page
 * deliberately avoids them and relies on exec/toast/fullScreen only.
 */

'use strict';

let cbSeq = 0;

function exec(command, options = {}) {
  return new Promise((resolve) => {
    const cbName = `softsim_exec_cb_${Date.now()}_${cbSeq++}`;
    window[cbName] = (code, stdout, stderr) => {
      resolve({ errno: code, stdout: stdout || '', stderr: stderr || '' });
      try { delete window[cbName]; } catch (e) { window[cbName] = undefined; }
    };
    try {
      ksu.exec(command, JSON.stringify(options), cbName);
    } catch (e) {
      resolve({ errno: -1, stdout: '', stderr: String(e) });
    }
  });
}

function toast(msg) {
  try { ksu.toast(String(msg)); } catch (e) { /* managers without toast */ }
}

const CLI = '/data/adb/modules/softsim/bin/softsim-cli';
const cli = (args) => exec(`${CLI} ${args}`);

const $ = (id) => document.getElementById(id);

function kv(k, v) {
  return `<span class="k">${k}</span><span class="v">${v}</span>`;
}

async function refreshStatus() {
  const r = await cli('status');
  if (r.errno !== 0 || !r.stdout.trim().startsWith('{')) {
    $('status').textContent = '读取失败：' + (r.stderr || r.stdout || `errno=${r.errno}`);
    $('badge').textContent = '错误';
    $('badge').classList.add('off');
    return;
  }
  let s;
  try { s = JSON.parse(r.stdout); } catch (e) {
    $('status').textContent = 'JSON 解析失败：' + e;
    return;
  }
  $('ver').textContent = s.version || '';
  const running = s.bridge && s.bridge.running;
  $('badge').textContent = running ? '桥接运行中' : '桥接未运行';
  $('badge').classList.toggle('off', !running);

  const d = s.device || {};
  const c = s.config || {};
  $('status').innerHTML = [
    kv('桥接进程', running ? `运行 (pid ${s.bridge.pid})` : '未运行'),
    kv('后端模式', c.backend || '-'),
    kv('前端接口', c.frontend || '-'),
    kv('服务地址', c.bridge_server || '-'),
    kv('SIM 状态', d.sim_state || '-'),
    kv('vsim.status', d.vsim_status === '' ? '(未设置)' : (d.vsim_status ?? '-')),
    kv('运营商', d.operator || '-'),
    kv('网络', d.network || '-'),
    kv('数据连接', d.data_state || '-'),
    kv('Zygisk 模块', s.zygisk_so ? '已安装' : '未安装'),
  ].join('');

  $('BRIDGE_SERVER').value = c.bridge_server || '';
  $('SLOT').value = c.slot || '0';
}

async function loadAutostart() {
  const r = await cli('config get AUTOSTART');
  $('AUTOSTART').value = r.stdout.trim() === '1' ? '1' : '0';
}

async function runAction(args, okMsg) {
  toast('执行中…');
  const r = await cli(args);
  if (r.errno === 0) toast(okMsg);
  else toast('失败：' + (r.stderr || r.stdout || `errno=${r.errno}`));
  await refreshStatus();
}

$('refresh').onclick = refreshStatus;
$('bridge-start').onclick = () => runAction('bridge start', '桥接已启动');
$('bridge-stop').onclick = () => runAction('bridge stop', '桥接已停止');
$('policy-apply').onclick = () => runAction('policy apply', '数据策略已应用');

$('save-config').onclick = async () => {
  const server = $('BRIDGE_SERVER').value.trim();
  const slot = $('SLOT').value.trim();
  const auto = $('AUTOSTART').value;
  await cli(`config set BRIDGE_SERVER ${server}`);
  await cli(`config set SLOT ${slot}`);
  await cli(`config set AUTOSTART ${auto}`);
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
})();
