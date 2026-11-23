'use strict';
// 实验性 patch：在 qcril 计算 UIM Remote app 状态前，把 modem 上报的卡应用
// 从 SIM(1)+RUIM(3)/DETECTED(1) 改成 USIM(2)/READY(7)，并同步 GW 主应用索引。
// 偏移来自 qcril-nr/include/modules/uim/qcril_uim_srvc.h 的 qmi_uim_card_status_type：
// index_gw_pri@4, num_slots@16, card[0]@20, num_app@36, application[0]@40,
// app stride 72, app_type+0, app_state+4, perso_state+8, perso_feature+12, aid_len+18, aid+19。

var PATCH = (typeof PATCH_APP !== 'undefined') ? PATCH_APP : true;
var APP_TYPE = {0: 'UNKNOWN', 1: 'SIM', 2: 'USIM', 3: 'RUIM', 4: 'CSIM', 5: 'ISIM'};
var APP_STATE = {0: 'UNKNOWN', 1: 'DETECTED', 2: 'PIN_REQ', 3: 'PUK_REQ',
                 4: 'PERSO_CHECK', 5: 'PIN_BLOCKED', 6: 'ILLEGAL', 7: 'READY'};

function log(msg) {
    send({tag: typeof DRIVER_TAG !== 'undefined' ? DRIVER_TAG : 'app-patch', msg: String(msg)});
}

function withModule(name, cb) {
    var m = Process.findModuleByName(name);
    if (m) { cb(m); return; }
    var n = 0;
    var id = setInterval(function () {
        var mm = Process.findModuleByName(name);
        if (mm) { clearInterval(id); cb(mm); }
        else if (++n > 100) { clearInterval(id); log('[!] module missing ' + name); }
    }, 300);
}

withModule('libril-qc-hal-qmi.so', function (mod) {
    var sym = '_ZN37qcril_uim_determine_card_app_init_status_and_send_indicationEjPK24qmi_uim_card_status_type';
    // 上面是猜测的名字，真实符号以 enumerateExports 匹配为准
    var addr = null;
    mod.enumerateExports().forEach(function (e) {
        if (e.type === 'function' && e.name.indexOf('qcril_uim_determine_card_app_init_status_and_send_indication') >= 0) {
            addr = e.address;
            log('[+] found determine fn ' + e.name + ' @' + e.address);
        }
    });
    if (!addr) { log('[!] determine fn not found'); return; }

    Interceptor.attach(addr, {
        onEnter: function (args) {
            var slot = args[0].toInt32();
            var cs = args[1];
            if (cs.isNull()) return;
            var numSlots = cs.add(16).readU8();
            var cardState = cs.add(20).readU32();
            var nApp = cs.add(36).readU8();
            log('ENTER slot=' + slot + ' num_slots=' + numSlots +
                ' card_state=' + cardState + ' nApp=' + nApp +
                ' idx_gw_pri=0x' + cs.add(4).readU16().toString(16));
            for (var i = 0; i < Math.min(nApp, 4); i++) {
                var app = cs.add(40 + i * 72);
                var t = app.readU32(), s = app.add(4).readU32(), p = app.add(8).readU32();
                log('  app[' + i + '] type=' + t + '(' + (APP_TYPE[t] || '?') +
                    ') state=' + s + '(' + (APP_STATE[s] || '?') + ') perso=' + p +
                    ' aid_len=' + app.add(18).readU8());
            }
            if (PATCH && nApp > 0) {
                var a0 = cs.add(40);
                var usimAid = [0xA0,0x00,0x00,0x00,0x87,0x10,0x02,0xFF,
                               0x86,0xFF,0x03,0x89,0xFF,0xFF,0xFF,0xFF];
                a0.writeU32(2);       // USIM
                a0.add(4).writeU32(7); // READY
                a0.add(8).writeU32(2); // perso READY
                a0.add(12).writeU32(0);
                a0.add(18).writeU8(usimAid.length);
                a0.add(19).writeByteArray(usimAid);
                cs.add(36).writeU8(1);        // 只保留一个 USIM app，去掉 RUIM
                cs.add(4).writeU16(0);        // index_gw_pri -> slot0/app0
                cs.add(6).writeU16(0xFFFF);   // index_1x_pri invalid
                cs.add(8).writeU16(0xFFFF);
                cs.add(10).writeU16(0xFFFF);
                log('PATCHED num_app=1, app[0]=USIM/READY+aid, idx_gw_pri=0, 1x invalid');
            }
        }
    });
});
