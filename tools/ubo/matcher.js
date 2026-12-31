import snfe from '@gorhill/ubo-core/js/static-net-filtering.js';
import {CompiledListReader} from '@gorhill/ubo-core/js/static-filtering-io.js';
import {FilteringContext} from '@gorhill/ubo-core/js/filtering-context.js';
import suffixes from '@gorhill/ubo-core/lib/publicsuffixlist/publicsuffixlist.js';
import selfie from '@gorhill/ubo-core/build/publicsuffixlist.json';
// URLs have already been parsed and IDNA-normalized in Rust.
selfie.buf32=Uint32Array.from(Object.values(selfie.buf32));
if (!suffixes.fromSelfie(selfie)) throw Error('PSL');
globalThis.init = rules => {
    snfe.reset(); snfe.fromCompiled(new CompiledListReader(rules)); snfe.freeze();
    const c=new FilteringContext();
    return (originURL,url,type)=>snfe.matchRequest(c.fromDetails({originURL,url,type}))===1;
};
