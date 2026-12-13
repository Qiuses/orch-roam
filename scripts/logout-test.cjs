const assert = require('node:assert/strict');
const fs = require('node:fs');
const code=fs.readFileSync('ui/app.js','utf8');
const html=fs.readFileSync('ui/index.html','utf8');
const elements={};
function make(){return {dataset:{},focus(){},classList:{toggle(){},remove(){},add(){}},children:[],append(...a){this.children.push(...a)},get childElementCount(){return this.children.length},replaceChildren(){this.children=[]},querySelectorAll(){return this.children.filter(e=>e.type==='password')},addEventListener(k,f){this[k]=f}}}
const $=id=>{assert(html.includes('id="'+id+'"'),id);return elements[id]??=make()};
const document={querySelectorAll:()=>[],createElement:make,querySelector:()=>({value:'keep'})};
let loginOAuth={};
let statusData={accounts:[{id:"known"}],capsules:["a","a","b","known"].map(account_id=>({account_id,dirty_count:1})),dirty_files:['updated']};
let payload;
const refreshStatus=async()=>{},invoke=async(n,p)=>{payload=p;return {message:'ok'}},showToast=()=>{};
eval(code.slice(code.indexOf('function syncLogoutTokenBox'),code.indexOf('$("btnRefreshAll").addEventListener')));
(async()=>{
 await $('btnOpenLogout').click();
 const inputs=$('logoutTokenBox').querySelectorAll();
 assert.equal(inputs.length,2);
 inputs[0].value='A';inputs[1].value='B';
 await $('btnConfirmLogout').click();
 assert.deepEqual(payload.accountTokens,{a:'A',b:'B'});
 assert.equal(payload.tokenOverride,null);
 assert.equal($('logoutTokenBox').childElementCount,0);
 payload=null;
 statusData={dirty_files:[]};
 await $('btnOpenLogout').click();
 assert.equal($('chkLogoutPush').checked,true);
 $('chkLogoutPush').checked=false;
 $('chkLogoutPush').change();
 await $('btnConfirmLogout').click();
 assert.equal(payload,null);
 $('confirmDiscard').checked=true;
 await $('btnConfirmLogout').click();
 assert.equal(payload.pushToCloud,false);
 console.log('logout UI checks passed');
})()
