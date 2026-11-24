'use strict';
/* Second-stage hook: capture the plaintext Ki as it reaches the Milenage
 * state class (io.vsim.card.f.g) or the SE auth implementations.
 * Attach only; no install, no exfiltration beyond the local frida log. */

function hex(bytes) {
    var out = [];
    for (var i = 0; i < bytes.length; i++) out.push(('0' + (bytes[i] & 0xff).toString(16)).slice(-2));
    return out.join('');
}

function tryByteString(v) {
    try { return hex(v.toByteArray()); } catch (e) { return String(v); }
}

Java.perform(function () {
    console.log('[*] redtea key hook loaded');

    // 1. SE auth implementations: decrypt/wrap entry points.
    ['io.vsim.se.AuthTeeImpl', 'io.vsim.se.AuthTeeOppoImpl', 'io.vsim.se.AuthRkbImpl']
        .forEach(function (name) {
            try {
                var Cls = Java.use(name);
                var methods = Cls.class.getDeclaredMethods();
                console.log('[*] ' + name + ' methods: ' + methods.map(function (m) { return m.getName(); }).join(','));
                ['authenticate', 'aesEncrypt', 'decrypt', 'aesDecrypt'].forEach(function (mname) {
                    if (!Cls[mname]) return;
                    Cls[mname].overloads.forEach(function (m) {
                        m.implementation = function () {
                            var args = [];
                            for (var i = 0; i < arguments.length; i++) {
                                args.push(typeof arguments[i] === 'object' && arguments[i] !== null && arguments[i].toByteArray
                                    ? tryByteString(arguments[i]) : String(arguments[i]));
                            }
                            console.log('[' + name + '.' + mname + '] args=' + args.join(' | '));
                            var result = m.apply(this, arguments);
                            if (result && result.toByteArray) console.log('[' + name + '.' + mname + '] ret=' + tryByteString(result));
                            else console.log('[' + name + '.' + mname + '] ret=' + result);
                            return result;
                        };
                    });
                });
            } catch (e) { console.log('[!] ' + name + ': ' + e); }
        });

    // 2. Milenage state class: instance fields carry K / OPc / SQN.
    try {
        var G = Java.use('io.vsim.card.f.g');
        G.$init.overloads.forEach(function (m) {
            m.implementation = function () {
                console.log('[milenage.g $init] args=' + arguments.length);
                for (var i = 0; i < arguments.length; i++) {
                    var a = arguments[i];
                    if (a && a.toByteArray) console.log('  arg' + i + '[' + a.length + ']=' + tryByteString(a));
                    else console.log('  arg' + i + '=' + a);
                }
                var ret = m.apply(this, arguments);
                // dump candidate 16-byte instance fields after construction
                try {
                    var myself = Java.cast(this, G);
                    var fields = G.class.getDeclaredFields();
                    for (var j = 0; j < fields.length; j++) {
                        fields[j].setAccessible(true);
                        var v = fields[j].get(myself);
                        if (v && v.toByteArray && v.length >= 8 && v.length <= 32) {
                            console.log('  field ' + fields[j].getName() + '[' + v.length + ']=' + tryByteString(v));
                        }
                    }
                } catch (e2) { console.log('  field dump error: ' + e2); }
                return ret;
            };
        });
        console.log('[*] io.vsim.card.f.g hooked');
    } catch (e) { console.log('[!] io.vsim.card.f.g: ' + e); }

    // 3. Card factory: card construction from profile.
    try {
        var F = Java.use('io.vsim.card.CardFactory');
        F.create.overloads.forEach(function (m) {
            m.implementation = function () {
                console.log('[CardFactory.create] entered');
                return m.apply(this, arguments);
            };
        });
        console.log('[*] CardFactory.create hooked');
    } catch (e) { console.log('[!] CardFactory: ' + e); }

    // 4. TeeEngine: TEE key unwrap.
    try {
        var T = Java.use('io.vsim.se.TeeEngine');
        T.class.getDeclaredMethods().forEach(function (mm) {
            var name = mm.getName();
            if (!/decrypt|encrypt|unwrap|generate/i.test(name)) return;
            try {
                T[name].overloads.forEach(function (m) {
                    m.implementation = function () {
                        var ret = m.apply(this, arguments);
                        if (ret && ret.toByteArray) console.log('[TeeEngine.' + name + '] ret=' + tryByteString(ret));
                        else console.log('[TeeEngine.' + name + '] ret=' + ret);
                        return ret;
                    };
                });
            } catch (e3) { }
        });
        console.log('[*] TeeEngine hooked');
    } catch (e) { console.log('[!] TeeEngine: ' + e); }
});
