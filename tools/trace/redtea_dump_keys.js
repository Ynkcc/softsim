'use strict';
/* Dump the in-memory Milenage state of the resident virtual card.
 * The card engine lives in a dynamically loaded dex; locate the right
 * classloader first, then read Ki/OPc instance fields of io.vsim.card.f.g. */

function hex(bytes) {
    var out = [];
    for (var i = 0; i < bytes.length; i++) out.push(('0' + (bytes[i] & 0xff).toString(16)).slice(-2));
    return out.join('');
}

Java.perform(function () {
    console.log('[*] enumerating classloaders');
    var targetLoader = null;
    Java.enumerateClassLoaders({
        onMatch: function (loader) {
            try {
                var test = loader.loadClass('io.vsim.card.f.g');
                if (test) {
                    console.log('[*] FOUND loader: ' + loader);
                    targetLoader = loader;
                }
            } catch (e) { }
        },
        onComplete: function () {
            if (!targetLoader) {
                console.log('[!] no loader for io.vsim.card.f.g');
                return;
            }
            Java.classFactory.loader = targetLoader;
            var G = Java.use('io.vsim.card.f.g');
            var fields = G.class.getDeclaredFields();
            console.log('[*] g fields: ' + fields.length);
            var seen = 0;
            Java.choose('io.vsim.card.f.g', {
                onMatch: function (inst) {
                    seen++;
                    console.log('=== g instance #' + seen + ' @' + inst.hashCode() + ' ===');
                    fields.forEach(function (f) {
                        f.setAccessible(true);
                        try {
                            var v = f.get(inst);
                            if (v === null) { console.log(f.getName() + ' = null'); return; }
                            if (f.getType().getName() === '[B') {
                                var b = Java.cast(v, Java.use('[B'));
                                console.log(f.getName() + ' [' + b.length + '] = ' + hex(b));
                            } else if (v.toByteArray) {
                                console.log(f.getName() + ' [' + v.length + '] = ' + hex(v.toByteArray()));
                            } else {
                                console.log(f.getName() + ' = ' + v);
                            }
                        } catch (e) { console.log(f.getName() + ' err: ' + e); }
                    });
                },
                onComplete: function () { console.log('[*] total g instances: ' + seen); },
            });
        },
    });
});
