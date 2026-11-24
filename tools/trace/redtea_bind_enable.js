'use strict';
/* Reflectively bind SoftSimConsole to ISoftSimService, wait, then enableCard.
 * Loaded via frida CLI (Java bridge available). Hooks card-build path too. */

function hex(bytes) {
    var out = [];
    for (var i = 0; i < bytes.length; i++) out.push(('0' + (bytes[i] & 0xff).toString(16)).slice(-2));
    return out.join('');
}

Java.perform(function () {
    console.log('[*] bind+enable script loaded');

    // Hooks on card build (main process).
    try {
        var Bpp = Java.use('io.vsim.profile.bean.BoundProfilePackage');
        ['ki', 'opc', 'imsi', 'iccid', 'spn', 'rplmn', 'rotation', 'xoring'].forEach(function (n) {
            var g = 'get' + n.charAt(0).toUpperCase() + n.slice(1);
            if (Bpp[g]) Bpp[g].implementation = function () {
                var v = this[g](); console.log('[BPP.' + n + '] = ' + v); return v;
            };
        });
        console.log('[*] BPP hooked');
    } catch (e) { console.log('[!] BPP: ' + e); }
    try {
        var F = Java.use('io.vsim.card.CardFactory');
        F.create.overloads.forEach(function (m) {
            m.implementation = function () {
                console.log('[CardFactory.create] entered');
                return m.apply(this, arguments);
            };
        });
        console.log('[*] CardFactory hooked');
    } catch (e) { console.log('[!] CardFactory: ' + e); }
    try {
        var C = Java.use('com.redteamobile.masterbase.sim.SoftSimConsole');
        C.addProfile.overloads.forEach(function (m) {
            m.implementation = function () {
                console.log('[SoftSimConsole.addProfile] resource(' + (arguments[0] ? arguments[0].length : 0) + ')');
                return m.apply(this, arguments);
            };
        });
    } catch (e) { console.log('[!] SSC: ' + e); }

    var consoleObj = null;
    Java.choose('com.redteamobile.masterbase.sim.SoftSimConsole', {
        onMatch: function (i) { if (!consoleObj) consoleObj = i; },
        onComplete: function () {},
    });
    if (!consoleObj) { console.log('[!] no SoftSimConsole instance'); return; }
    console.log('[*] console @' + consoleObj.hashCode());

    // Reflective call of private bindService().
    try {
        var cls = Java.cast(consoleObj.getClass(), Java.use('java.lang.Class'));
        var method = cls.getDeclaredMethod('bindService', Java.array('java.lang.Class', []));
        method.setAccessible(true);
        method.invoke(consoleObj, Java.array('java.lang.Object', []));
        console.log('[*] bindService() invoked');
    } catch (e) { console.log('[!] bindService: ' + e); }

    // Wait for service, then enable the stored profile.
    setTimeout(function () {
        Java.perform(function () {
            var iccid = '8965012602090074001F';
            [0, 1].forEach(function (slot) {
                try {
                    var ret = consoleObj.enableCard(slot, iccid);
                    console.log('[enable] slot=' + slot + ' -> ' + ret);
                } catch (e) { console.log('[enable] slot=' + slot + ' err ' + e); }
            });
        });
    }, 5000);
});
