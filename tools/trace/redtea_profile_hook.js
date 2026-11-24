'use strict';
/* Hook com.redteamobile.roaming to capture the plaintext vSIM profile
 * (BoundProfilePackage: ki/opc/imsi/iccid/apn) during an in-app activation.
 * Artifacts go to console (frida CLI log) only; nothing is sent anywhere. */

function bytesToHex(arr) {
    var out = [];
    for (var i = 0; i < arr.length; i++) {
        out.push(('0' + (arr[i] & 0xff).toString(16)).slice(-2));
    }
    return out.join('');
}

function dumpBpp(bpp, tag) {
    try {
        var fields = ['ki', 'opc', 'imsi', 'iccid', 'msisdn', 'spn', 'smsp', 'rplmn',
            'rotation', 'xoring', 'acc', 'packageName', 'signature', 'simType'];
        var ints = ['encryptionMode', 'rat'];
        var lists = ['fplmns', 'hplmns', 'oplmns'];
        console.log('==== BPP ' + tag + ' ====');
        fields.forEach(function (name) {
            var getter = 'get' + name.charAt(0).toUpperCase() + name.slice(1);
            if (bpp[getter]) {
                var v = bpp[getter]();
                console.log(name + ' = ' + v);
            }
        });
        ints.forEach(function (name) {
            var getter = 'get' + name.charAt(0).toUpperCase() + name.slice(1);
            if (bpp[getter]) console.log(name + ' = ' + bpp[getter]());
        });
        lists.forEach(function (name) {
            var getter = 'get' + name.charAt(0).toUpperCase() + name.slice(1);
            if (bpp[getter]) console.log(name + ' = ' + bpp[getter]());
        });
    } catch (e) {
        console.log('dumpBpp error: ' + e);
    }
}

Java.perform(function () {
    console.log('[*] redtea profile hook loaded');

    // 1. Network-layer AES decryption (ciphertext in, plaintext out).
    try {
        var AESUtil = Java.use('com.redteamobile.masterbase.remote.encrypt.AESUtil');
        AESUtil.decryptAES.overloads.forEach(function (m) {
            m.implementation = function () {
                var result = m.apply(this, arguments);
                try {
                    var plain = result ? bytesToHex(result) : '(null)';
                    console.log('[AESUtil.decryptAES] -> hex[' + (result ? result.length : 0) + ']=' + plain);
                    try {
                        var s = Java.use('java.lang.String').$new(result, 'UTF-8');
                        console.log('[AESUtil.decryptAES] -> utf8: ' + s);
                    } catch (e2) { /* binary */ }
                } catch (e) { console.log('decryptAES log error ' + e); }
                return result;
            };
        });
        console.log('[*] AESUtil.decryptAES hooked');
    } catch (e) { console.log('[!] AESUtil not found: ' + e); }

    // 2. BoundProfilePackage getters: the plaintext credentials surface here
    //    no matter which code path constructed it.
    try {
        var Bpp = Java.use('io.vsim.profile.bean.BoundProfilePackage');
        ['ki', 'opc', 'imsi', 'iccid', 'msisdn', 'spn', 'smsp', 'rplmn', 'rotation',
            'xoring', 'acc', 'packageName', 'signature', 'simType'].forEach(function (name) {
            var getter = 'get' + name.charAt(0).toUpperCase() + name.slice(1);
            if (Bpp[getter]) {
                Bpp[getter].implementation = function () {
                    var v = this[getter]();
                    console.log('[BPP.' + name + '] = ' + v);
                    return v;
                };
            }
        });
        Bpp.getEncryptionMode.implementation = function () {
            var v = this.getEncryptionMode();
            console.log('[BPP.encryptionMode] = ' + v);
            return v;
        };
        console.log('[*] BoundProfilePackage getters hooked');
    } catch (e) { console.log('[!] BoundProfilePackage not found: ' + e); }

    // 3. SoftSimConsole.addProfile: resource string as delivered by the server.
    try {
        var Ssc = Java.use('com.redteamobile.masterbase.sim.SoftSimConsole');
        Ssc.addProfile.overloads.forEach(function (m) {
            m.implementation = function () {
                console.log('[SoftSimConsole.addProfile] resource(' +
                    (arguments[0] ? arguments[0].length : 0) + ')= ' + arguments[0]);
                console.log('[SoftSimConsole.addProfile] orderNo=' + arguments[2] +
                    ' apns=' + arguments[3]);
                return m.apply(this, arguments);
            };
        });
        console.log('[*] SoftSimConsole.addProfile hooked');
    } catch (e) { console.log('[!] SoftSimConsole not found: ' + e); }

    // 4. Converter: profile -> card, with AkaParam fully assembled.
    try {
        var Conv = Java.use('io.vsim.card.util.CardProfileConverter');
        Conv.buildNaaProfile.implementation = function (bpp) {
            console.log('[CardProfileConverter.buildNaaProfile] entered');
            dumpBpp(bpp, 'via buildNaaProfile');
            return this.buildNaaProfile(bpp);
        };
        console.log('[*] CardProfileConverter.buildNaaProfile hooked');
    } catch (e) { console.log('[!] CardProfileConverter not found: ' + e); }
});
