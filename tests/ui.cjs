const {readFileSync,writeFileSync,mkdtempSync,copyFileSync}=require('node:fs')
const {tmpdir}=require('node:os')
const {join}=require('node:path')
const {pathToFileURL}=require('node:url')
const {spawnSync}=require('node:child_process')
const dir=mkdtempSync(join(tmpdir(),'next-ui-'))
const source=readFileSync('ui/index.html','utf8')
for(const name of ['app.css','app.js','mark.svg','roam.svg'])copyFileSync('ui/'+name,join(dir,name))
function mock(mode){
 const info={head:'678134abcf',dirty:1,deleted:0,count:12,checked:1797140060,conflicts:[]}
 const repos=[{id:6,name:'demo/Identity',branch:'main',core:true,purpose:'了解我，持续维护我的背景、偏好和协作方式。',info:{...info,dirty:0}},{id:8,name:'demo/Studio',branch:'main',purpose:'记录项目目标、资料、关键决定和下一步。',info}]
 const data={user:{id:1,login:'demo'},auth:true,repos,settings:{hosts:[],turns:false,auto:false}}
 window.__TAURI__={core:{invoke:async(cmd,{action,data:d})=>{
  if(action==='status')return mode==='login'?{user:null}:data
  if(action==='tree')return {head:info.head,checked:info.checked,rows:[{path:'文稿/项目简介.md',state:'local'},{path:'笔记/进度.md',state:'equal'}]}
  if(action==='preview')return {local:{text:'# 目标\n本机新增\n<img src=x id=attack>',size:33,version:'abcd1234'},cloud:{text:'# 目标\n原文',size:15,version:'cafebabe'}}
  if(action==='list')return [{id:7,name:'demo/Imported'}]
  if(action==='mount'){repos.push({id:7,name:'demo/Imported',purpose:d.purpose,info});return {id:7}}
  if(action==='sync')throw new Error('simulated offline')
  if(action==='logout')throw new Error('logout should not be reached')
  throw new Error(action)
 }}}
 document.addEventListener('DOMContentLoaded',async()=>{
  const tick=()=>new Promise(resolve=>setTimeout(resolve,30))
  const click=async(a,id='')=>{let el=document.querySelector('[data-act="'+a+'"]'+(id?'[data-id="'+id+'"]':''));if(!el)throw Error('missing '+a+id);el.click();await tick()}
  const check=(sel,msg)=>{if(!document.querySelector(sel))throw Error(msg)}
  await tick()
  if(mode==='login')check('.login','login')
  else{
   check('.card','home')
   if(mode!=='home'){
    await click('files','8');check('mark','preview');if(document.querySelector('#attack'))throw Error('unsafe HTML')
    if(mode!=='files'){
     await click('nav','agent');check('[data-act="record"]','record')
     await click('nav','home');await click('mount');await click('mountTab')
     check('#existing option[value="7"]','list')
     await click('save');check('dialog[open] [data-act="prompt"]','onboarding')
     await click('close');await click('leave');await click('syncLeave')
     check('.result.fail','sync failure');check('aside','logged in')
     if(!document.body.innerText.includes('simulated offline')||!document.body.innerText.includes('仍保持登录'))throw Error('missing error')
    }
   }
  }
  document.body.setAttribute('data-test','passed')
 })
}
for(const mode of ['login','home','files','all']){
 const path=join(dir,mode+'.html')
 writeFileSync(path,source.replace('<head>','<head><script>('+mock.toString()+')("'+mode+'")</script>'))
 const args=['--headless','--disable-gpu','--no-first-run','--disable-background-networking','--user-data-dir='+join(dir,'profile'),'--dump-dom','--virtual-time-budget=2200','--window-size='+(mode==='all'?'890,636':'1160,780')]
 const result=spawnSync(process.env.CHROME_BIN||'google-chrome',[...args,'--screenshot='+join(dir,mode+'.png'),pathToFileURL(path).href],{encoding:'utf8',timeout:30000})
 if(!result.stdout?.includes('data-test="passed"'))throw Error([mode,result.error,result.stderr?.slice(-400),result.stdout?.slice(-650)].join('\n'))
 console.log('PASS',mode,dir)
}
