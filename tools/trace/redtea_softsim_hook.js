'use strict';
/* Hook the :softsim host process where the virtual card actually lives.
 * Captures the full card-build path (BPP decode -> SecretData decrypt ->
 * Milenage init) and can invoke restoreCards() on demand. */

function hex(bytes) {
    var out = [];
    for (var i = 0; i < bytes.length; i++) out.push(('0' + (bytes[i] & 0xff).toString(16)).slice(-2));
    return out.join('');
}

Java.perform(function () {
    console.log('[*] softsim-process hook loaded');

    // BoundProfilePackage plaintext getters (decode happens here).
    try {
        var Bpp = Java.use('io.vsim.profile.bean.BoundProfilePackage');
        ['ki', 'opc', 'imsi', 'iccid', 'msisdn', 'spn', 'rplmn', 'rotation', 'xoring', 'simType', 'packageName', 'signature']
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
        Bpp.getEncryptionMode.implementation = function () {
            var v = this.getEncryptionMode();
            console.log('[BPP.encryptionMode] = ' + v);
            return v;
        };
        console.log('[*] BPP hooked');
    } catch (e) { console.log('[!] BPP: ' + e); }

    // Card construction from profile (decrypt happens around here).
    try {
        var F = Java.use('io.vsim.card.CardFactory');
        F.create.overloads.forEach(function (m) {
            m.implementation = function () {
                console.log('[CardFactory.create] entered, args=' + arguments.length);
                var ret = m.apply(this, arguments);
                console.log('[CardFactory.create] returned ' + ret);
                return ret;
            };
        });
        console.log('[*] CardFactory hooked');
    } catch (e) { console.log('[!] CardFactory: ' + e); }

    // SE auth (decrypt entry points).
    ['io.vsim.se.AuthTeeImpl', 'io.vsim.se.AuthTeeOppoImpl', 'io.vsim.se.AuthRkbImpl']
        .forEach(function (name) {
            try {
                var Cls = Java.use(name);
                Cls.class.getDeclaredMethods().forEach(function (mm) {
                    var name2 = mm.getName();
                    if (!/authenticate|aesEncrypt|rkbAesEncrypt|decrypt/i.test(name2)) return;
                    try {
                        Cls[name2].overloads.forEach(function (m) {
                            m.implementation = function () {
                                var args = [];
                                for (var i = 0; i < arguments.length; i++) {
                                    var a = arguments[i];
                                    args.push(a && a.toByteArray ? hex(a.toByteArray()) : String(a));
                                }
                                var ret = m.apply(this, arguments);
                                console.log('[' + name.split('.').pop() + '.' + name2 + '] args=' + args.join('|') +
                                    (ret && ret.toByteArray ? ' ret=' + hex(ret.toByteArray()) : ' ret=' + ret));
                                return ret;
                            };
                        });
                    } catch (e2) { }
                });
                console.log('[*] ' + name + ' hooked');
            } catch (e) { console.log('[!] ' + name + ': ' + e); }
        });

    // Milenage state class, including dynamic load.
    var hookedG = false;
    function hookMilenage() {
        if (hookedG) return;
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
            hookedG = true;
            console.log('[*] milenage g hooked');
        } catch (e) { console.log('[!] milenage: ' + e.message); }
    }
    hookMilenage();
    try {
        var ClassLoader = Java.use('java.lang.ClassLoader');
        ClassLoader.loadClass.overload('java.lang.String', 'boolean').implementation = function (name, resolve) {
            var result = this.loadClass(name, resolve);
            if (name === 'io.vsim.card.f.g') hookMilenage();
            return result;
        };
        console.log('[*] ClassLoader hook active');
    } catch (e) { console.log('[!] classloader: ' + e); }

    // SoftSimServiceStub: expose restore for on-demand invocation.
    try {
        var Stub = Java.use('com.redteamobile.virtual.softsim.client.SoftSimServiceStub');
        ['f0', 'restoreCards', 'W0', 'X0'].forEach(function (mname) {
            if (!Stub[mname]) return;
            Stub[mname].overloads.forEach(function (m) {
                m.implementation = function () {
                    console.log('[Stub.' + mname + '] called');
                    return m.apply(this, arguments);
                };
            });
        });
        console.log('[*] SoftSimServiceStub hooked');
        setTimeout(function () {
            Java.perform(function () {
                try {
                    Java.choose('com.redteamobile.virtual.softsim.client.SoftSimServiceStub', {
                        onMatch: function (stub) {
                            console.log('[restore] invoking W0() on stub @' + stub.hashCode());
                            try { stub.W0(); console.log('[restore] W0 done'); }
                            catch (e) { console.log('[restore] W0 error: ' + e); }
                            return;
                        },
                        onComplete: function () {},
                    });
                } catch (e) { console.log('[restore] choose: ' + e); }
            });
        }, 6000);
    } catch (e) { console.log('[!] Stub: ' + e); }
});
