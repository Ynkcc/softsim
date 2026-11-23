'use strict';
// Frida 17 script: best-effort QCI / data-bearer tracer for lmi qcrild.
// Injected by run_lmi_physical_qci.py with `var DRIVER_TAG = '...';` prepended.
//
// lmi radio HAL is android.hardware.radio@1.5 (no SetupDataCallResult.defaultQos),
// so this script cannot invent a QCI that RIL never exposes. It captures:
//   1. QMI QoS granted-info QCI (if the QMI QoS path is ever used);
//   2. data call list from RadioImpl_1_5 (cid/active/type/ifname/mtu);
//   3. bearer allocation update callbacks.
// If no QCI is printed, the modem/RIL did not expose one on this build.

var TAG = (typeof DRIVER_TAG !== 'undefined') ? DRIVER_TAG : 'qci';

function log(msg) {
    send({ tag: TAG, msg: String(msg) });
}

function hex(p, n) {
    if (!p || p.isNull() || n <= 0) return '';
    n = Math.min(n, 64);
    try {
        var a = new Uint8Array(p.readByteArray(n));
        var s = '';
        for (var i = 0; i < a.length; i++) s += ('0' + a[i].toString(16)).slice(-2);
        return s;
    } catch (e) {
        return '<unreadable>';
    }
}

function attach(mod, sym, label, handlers) {
    if (!mod) return false;
    var addr = null;
    try { addr = mod.findExportByName(sym); } catch (e) { /* ignore */ }
    if (!addr) {
        log('[!] MISSING ' + label + ' (' + sym + ')');
        return false;
    }
    try {
        Interceptor.attach(addr, handlers);
        log('[+] hook ' + label + ' @' + addr);
        return true;
    } catch (e) {
        log('[!] attach failed ' + label + ': ' + e);
        return false;
    }
}

function hookQmiQos() {
    var m = Process.findModuleByName('libqmi.so');
    if (!m) {
        log('[!] libqmi.so not loaded');
        return;
    }
    // qmi_qos_get_primary_granted_qos_info(client_handle, qos_identifier,
    //     qmi_qos_granted_info_rsp_type *granted_info, int *qmi_err_code)
    // On LP64: tx_valid@0, tx@8, rx_valid@96, rx@104;
    // qmi_qos_granted_flow_data_type.qos_flow_granted.umts_flow_desc.lte_qci @+84.
    // Absolute: tx_qci@92, rx_qci@188.
    attach(m, 'qmi_qos_get_primary_granted_qos_info', 'Qos::getPrimaryGranted', {
        onEnter: function (args) {
            this.g = args[2];
            this.client = args[0].toInt32();
            this.qosId = args[1].toInt32();
        },
        onLeave: function (ret) {
            var g = this.g;
            if (!g || g.isNull()) {
                log('[Qos::getPrimaryGranted] ret=' + ret.toInt32() + ' granted_info=NULL');
                return;
            }
            var txValid = g.readS32();
            var rxValid = g.add(96).readS32();
            var txQci = g.add(92).readU8();
            var rxQci = g.add(188).readU8();
            log('[Qos::getPrimaryGranted] ret=' + ret.toInt32() +
                ' client=' + this.client + ' qosId=' + this.qosId +
                ' tx_valid=' + txValid + ' tx_qci=' + txQci +
                ' rx_valid=' + rxValid + ' rx_qci=' + rxQci);
        }
    });
}

function dumpDataCallVec(vec, tag) {
    if (!vec || vec.isNull()) return;
    var n = vec.readU64().toNumber();
    var base = vec.add(8).readPointer();
    log('[' + tag + '] count=' + n + ' base=' + base);
    var max = Math.min(n, 8);
    for (var i = 0; i < max; i++) {
        var r = base.add(i * 112); // sizeof(SetupDataCallResult@1.5) == 112
        var cid = r.add(8).readS32();
        var active = r.add(12).readS32();
        var type = r.add(16).readS32();
        var mtuV4 = r.add(104).readS32();
        var mtuV6 = r.add(108).readS32();
        var ifname = '';
        try {
            var p = r.add(24).readPointer();
            if (!p.isNull()) ifname = p.readCString();
        } catch (e) { /* ignore */ }
        log('[' + tag + '] i=' + i + ' cid=' + cid +
            ' active=' + active + ' type=' + type +
            ' ifname=' + ifname + ' mtuV4=' + mtuV4 + ' mtuV6=' + mtuV6 +
            ' qci=<HAL1.5 has no defaultQos>');
    }
}

function hookDataCallList() {
    var m = Process.findModuleByName('libril-qc-hal-qmi.so');
    if (!m) {
        log('[!] libril-qc-hal-qmi.so not loaded');
        return;
    }
    var symResp = '_ZN13RadioImpl_1_527getDataCallListResponse_1_5EN7android8hardware5radio4V1_017RadioResponseInfoERKNS1_8hidl_vecINS2_4V1_519SetupDataCallResultEEE';
    attach(m, symResp, 'RadioImpl_1_5::getDataCallListResponse', {
        onEnter: function (args) { dumpDataCallVec(args[2], 'DataCallListResp'); }
    });

    var symInd = '_ZN13RadioImpl_1_523dataCallListChanged_1_5EN7android8hardware5radio4V1_019RadioIndicationTypeERKNS1_8hidl_vecINS2_4V1_519SetupDataCallResultEEE';
    attach(m, symInd, 'RadioImpl_1_5::dataCallListChanged', {
        onEnter: function (args) { dumpDataCallVec(args[2], 'DataCallListChanged'); }
    });

    // Bearer allocation update: gives bearerId/apn/cid but not QCI.
    attach(m, 'qcril_data_bearer_type_info_ind_update', 'qcril_data_bearer_type_info_ind_update', {
        onEnter: function (args) {
            var out = [];
            for (var i = 0; i < 6; i++) {
                try { out.push(args[i].toString()); } catch (e) { out.push('?'); }
            }
            log('[BearerUpdate] args=' + out.join(' '));
        }
    });
}

var role = Process.mainModule ? Process.mainModule.name : '';
log('=== hook_lmi_physical_qci loaded role=' + role + ' pid=' + Process.id + ' ===');
hookQmiQos();
hookDataCallList();
log('=== hooks installed ===');
