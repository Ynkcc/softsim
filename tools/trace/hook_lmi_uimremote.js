'use strict';
// Frida 17 script: UIM Remote HIDL full-path tracer for lmi (qcrild + probe).
// Injected by run_lmi_uimremote.py with a prepended `var DRIVER_TAG = '...';`.

var TAG = (typeof DRIVER_TAG !== 'undefined') ? DRIVER_TAG : 'lmi';
var EVENT_NAMES = {
    0: 'CONN_UNAVAILABLE', 1: 'CONN_AVAILABLE', 2: 'CARD_INSERTED',
    3: 'CARD_REMOVED', 4: 'CARD_ERROR', 5: 'CARD_RESET', 6: 'CARD_WAKEUP'
};
var IND_NAMES = {
    0: 'APDU_IND', 1: 'CONNECT_IND', 2: 'DISCONNECT_IND',
    3: 'POWER_DOWN_IND', 4: 'POWER_UP_IND', 5: 'CARD_RESET_IND',
    6: 'SRVC_UP_IND', 7: 'SRVC_DOWN_IND'
};
// 设备侧 HAL v1.0 实测：1=setCallback, 2=EventReq, 3=ApduReq
// （我们本地重建的 hal 生成码顺序相反：3=EventReq, 2=ApduReq）
var TX_NAMES = {1: 'setCallback', 2: 'EventReq', 3: 'ApduReq'};

function log(msg) {
    send({tag: TAG, msg: String(msg)});
}

function hex(p, n) {
    if (!p || p.isNull() || n <= 0) return '';
    n = Math.min(n, 96);
    try {
        var a = new Uint8Array(p.readByteArray(n));
        var s = '';
        for (var i = 0; i < a.length; i++) s += ('0' + a[i].toString(16)).slice(-2);
        return s;
    } catch (e) {
        return '<unreadable>';
    }
}

function humanize(name) {
    if (!name || name[0] !== '_') return name;
    var s = name.substring(2);
    var parts = [];
    var re = /(\d+)([A-Za-z_][A-Za-z0-9_]*)/g;
    var m;
    while ((m = re.exec(s)) !== null) {
        if (m[2].length >= 4) parts.push(m[2]);
    }
    return parts.length ? parts[parts.length - 1] : name;
}

function attach(mod, sym, label, handler) {
    var addr = null;
    try { addr = mod.findExportByName(sym); } catch (e) { /* ignore */ }
    if (!addr) {
        log('[!] MISSING ' + label + ' (' + sym + ')');
        return false;
    }
    try {
        Interceptor.attach(addr, handler);
        log('[+] hook ' + label + ' @' + addr);
        return true;
    } catch (e) {
        log('[!] attach failed ' + label + ': ' + e);
        return false;
    }
}

function withModule(name, cb) {
    var m = Process.findModuleByName(name);
    if (m) { cb(m); return; }
    var tries = 0;
    var id = setInterval(function () {
        var mm = Process.findModuleByName(name);
        if (mm) {
            clearInterval(id);
            cb(mm);
        } else if (++tries > 100) {
            clearInterval(id);
            log('[!] module never loaded: ' + name);
        }
    }, 300);
}

function makeRilHandler(label, kind) {
    return {
        onEnter: function (args) {
            var out = '';
            switch (kind) {
                case 'plain':
                case 'isReady':
                    break;
                case 'module_event': {
                    var ev = args[2];
                    var event = ev.isNull() ? -1 : ev.readS32();
                    var atrLen = ev.isNull() ? 0 : ev.add(4).readU32();
                    var atrPtr = ev.isNull() ? NULL : ev.add(8).readPointer();
                    out = 'token=' + args[1].toInt32() + ' event=' + event +
                          '(' + (EVENT_NAMES[event] || '?') + ') atr_len=' + atrLen +
                          ' atr=' + hex(atrPtr, atrLen);
                    break;
                }
                case 'module_apdu':
                    out = 'token=' + args[1].toInt32() + ' status=' + args[2].toInt32() +
                          ' len=' + args[3].toInt32() + ' data=' + hex(args[4], Math.min(args[3].toInt32(), 32));
                    break;
                case 'qmi_msg':
                    out = 'msg=' + args[1] + ' userData=' + args[2];
                    break;
                case 'impl_event': {
                    var e = args[2];
                    var event2 = e.isNull() ? -1 : e.readS32();
                    var vecLen = e.isNull() ? 0 : e.add(16).readU32();
                    var vecPtr = e.isNull() ? NULL : e.add(8).readPointer();
                    out = 'token=' + args[1].toInt32() + ' event=' + event2 +
                          '(' + (EVENT_NAMES[event2] || '?') + ') atr_size=' + vecLen +
                          ' atr=' + hex(vecPtr, vecLen);
                    break;
                }
                case 'impl_apdu': {
                    var size = args[3].isNull() ? 0 : args[3].add(8).readU32();
                    out = 'token=' + args[1].toInt32() + ' status=' + args[2].toInt32() +
                          ' size=' + size + ' rsp=' + hex(args[3].readPointer(), size);
                    break;
                }
                case 'apdu_ind':
                    out = 'len=' + args[1].toInt32() + ' cmd=' + hex(args[2], args[1].toInt32());
                    break;
                case 'resp':
                    out = 'token=' + args[1].toInt32() + ' status=' + args[2].toInt32() +
                          (args[2].toInt32() === 1 ? ' (FAILURE!)' : '');
                    break;
                case 'svc_ind':
                    out = 'serviceUp=' + (args[1].toInt32() !== 0);
                    break;
                case 'powerup':
                    out = 'a=' + args[1].toInt32() + ' b=' + args[2].toInt32() +
                          ' c=' + args[3].toInt32() + ' cls=' + args[4].toInt32();
                    break;
                case 'setcb':
                    out = 'response=' + args[1] + ' indication=' + args[2];
                    break;
                case 'ontransact': {
                    var code = args[1].toInt32();
                    out = 'code=' + code + '(' + (TX_NAMES[code] || 'base') + ')';
                    break;
                }
                default:
                    break;
            }
            log('[' + label + '] ENTER ' + out);
        },
        onLeave: function (ret) {
            if (kind === 'isReady') {
                log('[' + label + '] LEAVE ret=' + ret.toInt32() + (ret.toInt32() ? ' (READY)' : ' (NOT READY!)'));
            }
        }
    };
}

var RIL_HOOKS = [
    ['_ZN21UimRemoteClientModule7isReadyEv', 'Module::isReady', 'isReady'],
    ['_ZN21UimRemoteClientModule37qcril_uim_remote_client_request_eventEiP31qcril_uim_remote_event_req_type', 'Module::request_event', 'module_event'],
    ['_ZN21UimRemoteClientModule36qcril_uim_remote_client_request_apduEi28qcril_uim_remote_apdu_statusjPKh', 'Module::request_apdu', 'module_apdu'],
    ['_ZN21UimRemoteClientModule25handleUimRemoteIndMessageENSt3__110shared_ptrI24UimRmtQmiUimRemoteIndMsgEE', 'Module::handleUimRemoteInd', 'plain'],
    ['_ZN21UimRemoteClientModule26handleUimRemoteRespMessageENSt3__110shared_ptrI25UimRmtQmiUimRemoteRespMsgEE', 'Module::handleUimRemoteResp', 'plain'],
    ['_ZN21UimRemoteClientModule42handleUimRemoteCardAppInitStatusIndMessageENSt3__110shared_ptrI29UimRmtCardAppInitStatusIndMsgEE', 'Module::handleAppInitStatusInd', 'plain'],
    ['_ZN21UimRemoteClientModule22handleQcrilInitMessageENSt3__110shared_ptrI16QcrilInitMessageEE', 'Module::handleQcrilInit', 'plain'],
    ['_ZN28UimRemoteModemEndPointModule37qcril_uim_remote_client_request_eventEP28qmi_uim_remote_event_req_msgPv', 'EndPoint::qmi_event_req', 'qmi_msg'],
    ['_ZN28UimRemoteModemEndPointModule36qcril_uim_remote_client_request_apduEP27qmi_uim_remote_apdu_req_msgPv', 'EndPoint::qmi_apdu_req', 'qmi_msg'],
    ['_ZN28UimRemoteModemEndPointModule18handleQmiServiceUpENSt3__110shared_ptrI7MessageEE', 'EndPoint::handleQmiServiceUp', 'plain'],
    ['_ZN28UimRemoteModemEndPointModule13onQmiNotifyCbEP17qmi_client_structP22qmi_idl_service_object28qmi_client_notify_event_type', 'EndPoint::onQmiNotifyCb', 'plain'],
    ['_ZN28UimRemoteModemEndPointModule15onQmiUnsolIndCbENSt3__110shared_ptrI22qmi_uim_remote_ind_msgEE', 'EndPoint::onQmiUnsolIndCb', 'plain'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl11setCallbackERKN7android2spINS4_31IUimRemoteServiceClientResponseEEERKNS8_INS4_33IUimRemoteServiceClientIndicationEEE', 'Impl::setCallback', 'setcb'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl30UimRemoteServiceClientEventReqEiRKNS4_21UimRemoteEventReqTypeE', 'Impl::eventReq', 'impl_event'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl29UimRemoteServiceClientApduReqEiNS4_25UimRemoteClientApduStatusERKN7android8hardware8hidl_vecIhEE', 'Impl::apduReq', 'impl_apdu'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl28uimRemoteClientEventResponseEi32qcril_uim_remote_event_resp_type', 'Impl::eventRsp', 'resp'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl27uimRemoteClientApduResponseEi31qcril_uim_remote_apdu_resp_type', 'Impl::apduRsp', 'resp'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl25uimRemoteClientConnectIndEv', 'Impl::connectInd', 'plain'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl28uimRemoteClientDisconnectIndEv', 'Impl::disconnectInd', 'plain'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl23uimRemoteClientResetIndEv', 'Impl::resetInd', 'plain'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl25uimRemoteClientPowerUpIndEbib35qcril_uim_remote_voltage_class_type', 'Impl::powerUpInd', 'powerup'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl27uimRemoteClientPowerDownIndEb32qcril_uim_remote_power_down_mode', 'Impl::powerDownInd', 'plain'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl26uimRemoteClientSendApduIndEjPh', 'Impl::sendApduInd', 'apdu_ind'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl25uimRemoteClientServiceIndEb', 'Impl::serviceInd', 'svc_ind'],
    ['_ZN6vendor3qti8hardware5radio17uim_remote_client4V1_014implementation19UimRemoteClientImpl42uimRemoteClientCardAppInitStatusIndMessageEPK30UimRmtCardAppInitStatusIndData', 'Impl::appInitStatusInd', 'plain']
];

function hookRil() {
    withModule('libril-qc-hal-qmi.so', function (mod) {
        log('=== libril-qc-hal-qmi.so base=' + mod.base + ' ===');
        RIL_HOOKS.forEach(function (item) {
            attach(mod, item[0], item[1], makeRilHandler(item[1], item[2]));
        });
    });
}

function hookHalStub(version) {
    var modName = 'vendor.qti.hardware.radio.uim_remote_client@' + version + '.so';
    withModule(modName, function (mod) {
        log('=== ' + modName + ' base=' + mod.base + ' ===');
        var exps = mod.enumerateExports();
        var hooked = 0;
        exps.forEach(function (e) {
            if (e.type !== 'function') return;
            var n = e.name;
            var label = humanize(n);
            var kind = null;
            if (n.indexOf('BnHwUimRemoteServiceClient') >= 0 && n.indexOf('onTransact') >= 0) {
                kind = 'ontransact';
            } else if (n.indexOf('_hidl_') >= 0 &&
                       (n.indexOf('BnHwUimRemoteServiceClient') >= 0 ||
                        n.indexOf('BpHwUimRemoteServiceClient') >= 0)) {
                kind = 'plain';
            } else if (n.indexOf('BpHwUimRemoteServiceClientIndication') >= 0 &&
                       (label.indexOf('Ind') >= 0 || label.indexOf('onTransact') >= 0) &&
                       label.indexOf('Instrumentation') < 0) {
                kind = 'plain';
            } else if (n.indexOf('BnHwUimRemoteServiceClientIndication') >= 0 &&
                       label.indexOf('onTransact') >= 0) {
                kind = 'plain';
            } else if (n.indexOf('BnHwUimRemoteServiceClientResponse') >= 0 &&
                       label.indexOf('onTransact') >= 0) {
                kind = 'plain';
            }
            if (kind === null) return;
            var prefix = n.indexOf('BpHw') >= 0 ? 'BP' : (n.indexOf('BnHw') >= 0 ? 'BN' : '??');
            try {
                Interceptor.attach(e.address, {
                    onEnter: function (args) {
                        var extra = '';
                        if (kind === 'ontransact') {
                            var code = args[1].toInt32();
                            extra = ' code=' + code + '(' + (TX_NAMES[code] || 'base') + ')';
                        }
                        log('[' + version + '/' + prefix + '] ' + label + extra);
                    }
                });
                hooked++;
            } catch (err) {
                log('[!] attach ' + label + ' failed: ' + err);
            }
        });
        log('[+] ' + modName + ' hooked ' + hooked + ' stub functions');
    });
}

var role = Process.mainModule ? Process.mainModule.name : '';
log('=== script loaded role=' + role + ' pid=' + Process.id + ' ===');
if (role.indexOf('qcrild') >= 0) {
    hookRil();
    hookHalStub('1.0');
    hookHalStub('1.2');
} else {
    hookHalStub('1.0');
    hookHalStub('1.2');
}
log('=== hooks installed ===');
