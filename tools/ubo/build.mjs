// Build only: never execute downloaded rules. Ship the static network matcher,
// its PSL and compiled network rules, not Node, WASM or the list parser.
import fs from 'node:fs';
import {build} from 'esbuild';
import {StaticNetFilteringEngine} from '@gorhill/ubo-core';
import {CompiledListWriter} from '@gorhill/ubo-core/js/static-filtering-io.js';
const sn=await StaticNetFilteringEngine.create();
const net=fs.readFileSync('network.txt','utf8');
const compiled=sn.compileList({raw:net},sn.createCompiler(),new CompiledListWriter());
fs.writeFileSync('../../src/ubo/rules.txt', compiled);
await build({entryPoints:['matcher.js'],bundle:true,platform:'neutral',format:'iife',minify:true,legalComments:'none',banner:{js:`/*! uBlock Origin @gorhill/ubo-core 0.1.30, Copyright 2014-present Raymond Hill, GPL-3.0-or-later; see tools/ubo and licenses. */
globalThis.self=globalThis;globalThis.setTimeout=()=>0;globalThis.clearTimeout=()=>{};globalThis.console={log(){},warn(){},error(){},info(){}};`},outfile:'../../src/ubo/core.js'});
