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
 if(['first','build','project','import','launch','talk','invalid'].includes(mode))repos.length=0
 const data={user:{id:1,login:'demo'},auth:true,repos,settings:{hosts:[],turns:false,auto:false}}
 window.__TAURI__={core:{invoke:async(cmd,{action,data:d})=>{
  if(action==='status')return mode==='login'?{user:null}:data
  if(action==='tree')return {head:info.head,checked:info.checked,rows:[{path:'文稿/项目简介.md',state:'local'},{path:'笔记/进度.md',state:'equal'}]}
  if(action==='preview')return {local:{text:'# 目标\n本机新增\n<img src=x id=attack>',size:33,version:'abcd1234'},cloud:{text:'# 目标\n原文',size:15,version:'cafebabe'}}
  if(action==='create'){
   if(mode==='duplicate')throw Error('这个名字可能已被使用')
   if('purpose' in d||!d.name||typeof d.core!=='boolean')throw Error('creation must only need a name and preset')
   if(mode==='project'&&(d.core||d.name!=='我的小说'))throw Error('project payload')
   if(mode==='build'&&repos.length===0&&(!d.core||d.name!=='我的身份'))throw Error('core payload')
   const id=repos.length+11
   repos.push({id,core:d.core,name:'demo/ws-'+id,display:d.name,preset:true,info})
   return {id}
  }
  if(action==='copy'){
    if(!d.text.includes('OrchRoam')||!d.text.includes('库号 11'))throw Error('bad starter')
    document.body.dataset.copied='true'
    return {}
  }
  if(action==='host'){data.settings.hosts=[d.host];return {}}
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
  else if(!repos.length){
   check('.welcome','first start')
   if(document.querySelectorAll('input,textarea,select').length!==1)throw Error('too many fields')
   if(mode==='switch'){
     await click('mountTab');await click('mount')
     document.querySelector('#libraryName').value='切换后填写'
     await click('save')
     if(repos[0]?.display!=='切换后填写')throw Error('wrong input submitted')
   }else if(mode==='duplicate'){
     await click('firstCreate');check('dialog [data-act="mountTab"]','duplicate recovery')
     await click('mountTab');await click('save')
     if(repos[0]?.id!==7)throw Error('not imported')
   }else if(mode==='import'){
     await click('mountTab');check('#existing option[value="7"]','import');await click('save')
     check('dialog .apps','import next')
   }else if(mode!=='first'){
     if(mode==='project'||mode==='invalid'){
       await click('kind','project')
       const name=document.querySelector('#name')
       name.value=mode==='invalid'?'  ':'我的小说'
       name.dispatchEvent(new Event('input',{bubbles:true}))
       name.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}))
       await tick()
     }else await click('firstCreate')
     if(mode==='invalid'){
       if(repos.length||!document.querySelector('#notice').textContent.includes('名字'))throw Error('invalid name accepted')
     }else{
       check('dialog[open] .apps','connect in place')
       if(data.settings.hosts.length)throw Error('connected without consent')
       if(mode==='build'||mode==='project'||mode==='talk'){
         await click('choose','workbuddy');await click('quickLink')
         check('dialog .phrase','prompt')
         if(document.body.dataset.copied!=='true'||data.settings.hosts[0]!=='workbuddy')throw Error('no quick link')
         if(mode!=='talk'){
           await click('close')
           if(mode==='project')check('[data-act="core"]','optional identity')
           else{
             await click('mount')
             if(document.querySelectorAll('dialog input,dialog textarea,dialog select').length!==1)throw Error('extra project fields')
             document.querySelector('#libraryName').value='第二个库'
             await click('save')
             if(repos.length!==2||repos[1].core||!repos[0].core)throw Error('identity switched')
             check('dialog .phrase','connected host should skip setup')
             await click('close');repos[1].opened=true;await click('refresh')
             if(!document.querySelector('.guide').textContent.includes('AI 已打开'))throw Error('no receipt')
           }
         }
       }
     }
   }
  }
  else{
   check('.card','home')
   if(mode!=='home'){
    await click('files','8');check('mark','preview');if(document.querySelector('#attack'))throw Error('unsafe HTML')
    if(mode!=='files'){
     await click('nav','agent');check('[data-act="record"]','record')
     await click('nav','home');await click('mount');await click('mountTab')
     check('#existing option[value="7"]','list')
     await click('save');check('dialog[open] .apps','onboarding')
     await click('close');await click('leave');await click('syncLeave')
     check('.result.fail','sync failure');check('aside','logged in')
     if(!document.body.innerText.includes('simulated offline')||!document.body.innerText.includes('仍保持登录'))throw Error('missing error')
    }
   }
  }
  document.body.setAttribute('data-test','passed')
 })
}
for(const mode of ['first','launch','talk','switch','duplicate','invalid','build','project','import','login','home','files','all']){
 const path=join(dir,mode+'.html')
 writeFileSync(path,source.replace('<head>','<head><script>('+mock.toString()+')("'+mode+'")</script>'))
 const args=['--headless','--disable-gpu','--no-first-run','--disable-background-networking','--user-data-dir='+join(dir,'profile'),'--dump-dom','--virtual-time-budget=2200','--window-size='+((mode==='all'||mode==='launch')?'890,636':'1160,780')]
 const result=spawnSync(process.env.CHROME_BIN||'google-chrome',[...args,'--screenshot='+join(dir,mode+'.png'),pathToFileURL(path).href],{encoding:'utf8',timeout:30000})
 if(!result.stdout?.includes('data-test="passed"'))throw Error([mode,result.error,result.stderr?.slice(-400),result.stdout?.slice(-650)].join('\n'))
 console.log('PASS',mode,dir)
}
