'use strict';
/* Invoke SoftSimServiceStub.f0 directly in the :softsim process, with full
 * card-build hooks (BPP / CardFactory / SE auth) to capture plaintext Ki. */

function hex(bytes) {
    var out = [];
    for (var i = 0; i < bytes.length; i++) out.push(('0' + (bytes[i] & 0xff).toString(16)).slice(-2));
    return out.join('');
}

Java.perform(function () {
    console.log('[*] stub f0 script loaded');

    // Card-build hooks.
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
    ['io.vsim.se.AuthRkbImpl', 'io.vsim.se.AuthTeeImpl'].forEach(function (name) {
        try {
            var C = Java.use(name);
            ['rkbAesEncrypt', 'aesEncrypt', 'authenticate'].forEach(function (n) {
                if (!C[n]) return;
                C[n].overloads.forEach(function (m) {
                    m.implementation = function () {
                        var ret = m.apply(this, arguments);
                        console.log('[' + name.split('.').pop() + '.' + n + '] ret=' + (ret && ret.toByteArray ? hex(ret.toByteArray()) : ret));
                        return ret;
                    };
                });
            });
            console.log('[*] ' + name + ' hooked');
        } catch (e) { console.log('[!] ' + name + ': ' + e); }
    });

    var stub = null;
    Java.choose('com.redteamobile.virtual.softsim.client.SoftSimServiceStub', {
        onMatch: function (i) { if (!stub) stub = i; },
        onComplete: function () {},
    });
    if (!stub) { console.log('[!] no stub'); return; }
    console.log('[*] stub @' + stub.hashCode());
    setTimeout(function () {
        Java.perform(function () {
            var iccid = '8965012602090074001F';
            [0, 1].forEach(function (slot) {
                try {
                    var ret = stub.f0(slot, iccid, 'com.redteamobile.roaming', '454');
                    console.log('[f0] slot=' + slot + ' -> ' + ret);
                } catch (e) { console.log('[f0] slot=' + slot + ' err=' + e); }
            });
        });
    }, 5000);
});
