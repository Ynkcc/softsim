'use strict';
/* Combined RedTea hook for frida CLI (which injects the Java bridge):
 *  - captures the plaintext BoundProfilePackage (ki/opc/imsi/iccid)
 *  - captures SE auth decrypt results
 *  - dynamically hooks io.vsim.card.f.g (Milenage) once its classloader loads
 *  - a few seconds after load, invokes SoftSimConsole.enableCard(0, ICCID)
 *    to force the card-rebuild path without any purchase.
 */

var TARGET_ICCID = '8965012602090074001F';

function hex(bytes) {
    var out = [];
    for (var i = 0; i < bytes.length; i++) out.push(('0' + (bytes[i] & 0xff).toString(16)).slice(-2));
    return out.join('');
}

Java.perform(function () {
    console.log('[*] combined hook loaded');

    // --- dynamic classloader hook so late-loaded classes (io.vsim.card.f.g) are covered ---
    var hookedG = false;
    try {
        var ClassLoader = Java.use('java.lang.ClassLoader');
        ClassLoader.loadClass.overload('java.lang.String', 'boolean').implementation = function (name, resolve) {
            var result = this.loadClass(name, resolve);
            if (name === 'io.vsim.card.f.g' && !hookedG) {
                hookedG = true;
                hookMilenage();
            }
            return result;
        };
        console.log('[*] ClassLoader.loadClass hooked (waiting for io.vsim.card.f.g)');
    } catch (e) { console.log('[!] classloader: ' + e); }

    function hookMilenage() {
        try {
            var G = Java.use('io.vsim.card.f.g');
            G.$init.overloads.forEach(function (m) {
                m.implementation = function () {
                    console.log('[milenage.g $init] args=' + arguments.length);
                    for (var i = 0; i < arguments.length; i++) {
                        var a = arguments[i];
                        if (a && a.toByteArray) console.log('  arg' + i + '[' + a.length + ']=' + hex(a.toByteArray()));
                        else console.log('  arg' + i + '=' + a);
                    }
                    var ret = m.apply(this, arguments);
                    try {
                        var fields = G.class.getDeclaredFields();
                        for (var j = 0; j < fields.length; j++) {
                            fields[j].setAccessible(true);
                            var v = fields[j].get(this);
                            if (v && v.toByteArray && v.length >= 8 && v.length <= 32) {
                                console.log('  field ' + fields[j].getName() + '[' + v.length + ']=' + hex(v.toByteArray()));
                            }
                        }
                    } catch (e2) { console.log('  fielddump: ' + e2); }
                    return ret;
                };
            });
            console.log('[*] io.vsim.card.f.g hooked');
        } catch (e) { console.log('[!] milenage: ' + e); }
    }
    // the class may already be loaded in this process
    setTimeout(function () {
        Java.perform(function () { if (!hookedG) hookMilenage(); });
    }, 500);

    // --- SE auth: decrypt entry points ---
    ['io.vsim.se.AuthTeeImpl', 'io.vsim.se.AuthTeeOppoImpl', 'io.vsim.se.AuthRkbImpl']
        .forEach(function (name) {
            try {
                var Cls = Java.use(name);
                ['authenticate', 'aesEncrypt'].forEach(function (mname) {
                    if (!Cls[mname]) return;
                    Cls[mname].overloads.forEach(function (m) {
                        m.implementation = function () {
                            var ret = m.apply(this, arguments);
                            if (ret && ret.toByteArray) console.log('[' + name.split('.').pop() + '.' + mname + '] ret=' + hex(ret.toByteArray()));
                            else console.log('[' + name.split('.').pop() + '.' + mname + '] ret=' + ret);
                            return ret;
                        };
                    });
                });
                console.log('[*] ' + name + ' hooked');
            } catch (e) { console.log('[!] ' + name + ': ' + e); }
        });

    // --- BoundProfilePackage plaintext getters ---
    try {
        var Bpp = Java.use('io.vsim.profile.bean.BoundProfilePackage');
        ['ki', 'opc', 'imsi', 'iccid', 'msisdn', 'spn', 'rplmn', 'rotation', 'xoring', 'simType']
            .forEach(function (name) {
                var getter = 'get' + name.charAt(0).toUpperCase() + name.slice(1);
                if (Bpp[getter]) {
                    Bpp[getter].implementation = function () {
                        var v = this[getter]();
                        console.log('[BPP.' + name + '] = ' + v);
                        return v;
                    };
                }
            });
        console.log('[*] BPP getters hooked');
    } catch (e) { console.log('[!] BPP: ' + e); }

    // --- network AES ---
    try {
        var AESUtil = Java.use('com.redteamobile.masterbase.remote.encrypt.AESUtil');
        AESUtil.decryptAES.overloads.forEach(function (m) {
            m.implementation = function () {
                var result = m.apply(this, arguments);
                if (result) {
                    console.log('[AES.decryptAES] utf8: ' + Java.use('java.lang.String').$new(result, 'UTF-8'));
                }
                return result;
            };
        });
        console.log('[*] AESUtil hooked');
    } catch (e) { console.log('[!] AESUtil: ' + e); }

    // --- CardFactory ---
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

    // --- delayed trigger: force card rebuild ---
    setTimeout(function () {
        Java.perform(function () {
            try {
                var found = null;
                Java.choose('com.redteamobile.masterbase.sim.SoftSimConsole', {
                    onMatch: function (i) { if (!found) found = i; },
                    onComplete: function () {},
                });
                if (!found) { console.log('[trigger] no SoftSimConsole instance'); return; }
                console.log('[trigger] invoking enableCard(1, ' + TARGET_ICCID + ')');
                Java.scheduleOnMainThread(function () {
                    try {
                        var ret = found.enableCard(1, TARGET_ICCID);
                        console.log('[trigger] enableCard = ' + ret);
                    } catch (e) { console.log('[trigger] error: ' + e); }
                });
            } catch (e) { console.log('[trigger] choose: ' + e); }
        });
    }, 8000);
});
