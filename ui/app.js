'use strict'
const $=s=>document.querySelector(s)
const app=$('#app'), dialog=$('#modal')
const e=s=>String(s??'').replace(/[&<>"']/g,x=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[x]))
const glyphs={
 home:'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',
 folder:'M2 6a2 2 0 012-2h5l2 3h9a2 2 0 012 2v9a2 2 0 01-2 2H4a2 2 0 01-2-2zM2 10h20',
 sync:'M3 11a9 9 0 0115-6l3 3m0-5v5h-5M21 13a9 9 0 01-15 6l-3-3m0 5v-5h5',
 agent:'M4 6h16a2 2 0 012 2v10a2 2 0 01-2 2H4a2 2 0 01-2-2V8a2 2 0 012-2M12 6V2H9m-2 9v2m10-2v2m-8 3h6',
 file:'M5 2h9l5 5v15H5zM14 2v6h5M9 12h6M9 16h6',
 plus:'M12 5v14M5 12h14',close:'M5 5l14 14M5 19L19 5',
 core:'M2 12 12 2l10 10-10 10zM8 12l4-4 4 4-4 4z',
 copy:'M9 9h12v12H9zM15 6V3H3v12h3',up:'M12 16V3m-6 6 6-6 6 6M3 16v5h18v-5',
 down:'M12 3v13m-6-6 6 6 6-6M3 16v5h18v-5',
 arrow:'M4 12h16m-6-6 6 6-6 6',check:'m5 12 5 5L20 7',
 user:'M5 21a7 7 0 0114 0M16 7a4 4 0 11-8 0 4 4 0 018 0',
 logout:'M10 4H4v16h6m-1-8h12m-5-5 5 5-5 5',
 settings:'M3 7h5m5 0h8M3 17h9m5 0h4M13 7a2.5 2.5 0 11-5 0 2.5 2.5 0 015 0M17 17a2.5 2.5 0 11-5 0 2.5 2.5 0 015 0'
}
const icon=n=>n?'<svg aria-hidden="true" viewBox="0 0 24 24" stroke="currentColor" fill="none" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round"><path d="'+glyphs[n]+'"/></svg>':''
const button=(act,label,ico='',cls='',id='')=>`<button type="button" class="${cls}" data-act="${act}" data-id="${e(id)}">${icon(ico)}${e(label)}</button>`
const mini=(a,l,i,id)=>button(a,l,i,'small',id)
const brand='<div class="logo"><img src="mark.svg" alt="">OrchRoam <span class="beta">NEXT</span></div>'
const hosts={codex:'Codex / ChatGPT 本机工作模式',workbuddy:'WorkBuddy',agy:'Antigravity',claude:'Claude Desktop'}
const pages={home:'工作空间',folder:'文件浏览',sync:'同步中心',agent:'Agent 接入'}
const time=s=>s?new Date(s*1000).toLocaleString('zh-CN',{month:'numeric',day:'numeric',hour:'2-digit',minute:'2-digit'}):'尚未校验'
const short=s=>e(s?.slice(0,8)||'—')
const title=(h,p,btn='')=>`<header class="spread"><div><h1>${e(h)}</h1><p>${e(p)}</p></div><div class="actions">${btn}</div></header>`
let state={},page='home',selected,device,busy=false,nextPoll=0,noticeTimer,items=[],tree={},file='',results={},autoAt=Date.now(),mountDraft={},merge
const repo=id=>state.repos?.find(r=>r.id===Number(id))
const api=(action,data={})=>window.__TAURI__.core.invoke('request',{action,data:{...data,user:state.user?.id}})
function notice(s,fail=false){
 if(dialog.open){$('#error').textContent=s;return}
 const el=$('#notice');clearTimeout(noticeTimer);el.hidden=false;el.textContent=s;el.className=fail?'fail':''
 noticeTimer=setTimeout(()=>el.hidden=true,fail?11000:4000)
}
function modal(name,body,buttons='',wide=false){
 dialog.className=wide?'wide':''
 dialog.innerHTML=`<div class="spread"><h2>${e(name)}</h2>${button('close','关闭','close','ghost small')}</div>${body}<div id="error" role="alert"></div>${buttons?'<footer>'+buttons+'</footer>':''}`
 if(!dialog.open)dialog.showModal()
 dialog.scrollTop=0
}
function showLogin(){
 app.innerHTML=`<div class="login"><section class="art">${brand}<h1>带上你的记忆，<br><span>从任何地方继续。</span></h1></section>
 <section class="stack loginBox"><div class="caps">ORCHROAM NEXT　 /　 6.0 BETA 2</div>
 ${device?`<h1>在 GitHub 完成授权</h1><p>复制下方代码，在 GitHub 设备登录页输入。完成授权后，这里会自动打开。</p><div class="device">${e(device.code)}</div>${button('authorize','复制代码并打开 GitHub','arrow','primary')}<p id="wait" class="tiny">正在等待授权…</p>${button('cancel','取消登录','','ghost')}`:
 `<h1>${state.user?'重新授权 GitHub':'打开你的工作空间'}</h1><p>用私有仓库保存身份和项目。Agent 在本机读写，何时同步由你决定。</p>${button('login','使用 GitHub 登录','arrow','primary')}
 <p class="tiny">GitHub 将请求 repo 权限。授权保存在系统凭据中，重启后可继续使用。只会同步你选择挂载的库。</p>${state.user?button('cancel','返回工作空间','','ghost'):''}`}
 </section></div>`
}
function statusPill(r){
 const i=r.info
 const status=i.error?'检查失败':i.recover?'同步待恢复':i.conflicts.length?i.conflicts.length+' 项待整理':i.dirty?i.dirty+' 项本地变更':i.remote&&i.remote!==i.head?'云端有更新':'本地无变更'
 return `<span class="pill ${status==='本地无变更'?'':'amber'}">${status}</span>`
}
function nav(){
 const c=state.repos.reduce((n,r)=>n+r.info.conflicts.length+(r.info.dirty||0),0)
 return `<aside>${brand}<nav>${Object.entries(pages).map(([k,v])=>`<button class="nav ${page===k?'selected':''}" data-act="nav" data-id="${k}">${icon(k)}${v}${k==='sync'&&c?'<span class="pill amber">'+c+'</span>':''}</button>`).join('')}</nav>
 <div class="caps spread">已挂载 · ${state.repos.length}${button('mount','添加','plus','ghost small')}</div>
 <div class="sidelist">${state.repos.map(r=>`<button class="nav ${page==='folder'&&r.id===selected?'selected':''}" data-act="files" data-id="${r.id}">${icon(r.core?'core':'folder')}<span class="ellipsis" title="${e(r.name)}">${e(display(r))}</span></button>`).join('')}</div>
 <div class="account row"><span class="badge">${e(state.user.login[0].toUpperCase())}</span><div class="grow"><div class="ellipsis">@${e(state.user.login)}</div><div class="muted tiny">${state.auth?'已保存登录':'本地模式'}</div></div>${button('leave','退出','','small ghost')}</div></aside>`
}
const empty=()=>`<div class="blank center">${icon('folder')}<h3>还没有挂载库</h3><p>选择一个已有的 GitHub 私有仓库，或从空白开始。</p>${button('mount','添加库','plus')}</div>`
const display=r=>r.display||r.name.split('/').pop()
const libraryName=r=>r.display?r.display+' · '+r.name:r.name
const typeName=core=>core?'核心身份':'项目工作区'
const summary=core=>core?'让 AI 记住你在意的事和习惯的合作方式。':'让 AI 接着上次的进度，帮你把一件事做下去。'
const hasCore=()=>state.repos.some(r=>r.core)
let firstCore=true,skipWelcome=false,chosen='',firstNames=['','我的身份']
function steps(n){
 return '<div class="steps">'+['建一个库','连接 AI','开始对话'].map((t,i)=>`<span class="${n===i?'current':n>i?'done':''}"><i>${n>i?icon('check'):i+1}</i>${t}</span>`).join('')+'</div>'
}
function newName(core,value,id="name"){
 return `<label for="${id}">${core?'身份库名称':'项目名称'}</label>
 <input id="${id}" type="text" autocomplete="off" maxlength="80" placeholder="${core?'比如，我的身份':'比如，第一本小说'}" value="${e(value)}">
 <p class="tiny hint">支持中文。会在 @${e(state.user.login)} 下新建私有仓库，名称和类型写入仓库简介。</p>`
}
function welcome(){
 app.innerHTML=`<main class="welcome"><div class="welcomeTop spread">${brand}<div class="row muted tiny">@${e(state.user.login)}${button('leave','退出','','small ghost')}</div></div>
 <section class="welcomeSheet">
 <div class="scene"><div class="caps">ORCHROAM NEXT　/　BETA 2</div><h1>给你的第一个库<br>起个名字。</h1><p>先选一个就好。<br>剩下的，边聊边完善。</p></div>
 <div class="setup">${steps(0)}
 <div class="pick">${[true,false].map(core=>`<button data-act="kind" data-id="${core?'core':'project'}" aria-pressed="${firstCore===core}" class="${firstCore===core?'chosen':''}">${icon(core?'core':'folder')}${typeName(core)}</button>`).join('')}</div>
 <div class="example"><b>${firstCore?'从你自己开始':'从一件事开始'}</b><p>${summary(firstCore)}</p><span>你可以直接说「${firstCore?'我喜欢先听结论，再看细节。':'我想写一本书，今天先定个方向。'}」</span></div>
 ${newName(firstCore,firstNames[Number(firstCore)])}
 ${button('firstCreate','创建'+(firstCore?'身份库':'项目'),'arrow','primary')}
 ${button('mountTab','已有 GitHub 仓库？从这里导入','','ghost')}
 </div></section><div class="welcomeBottom">${button('skip','稍后设置，进入工作空间','','small ghost')}</div></main>`
}
function guide(){
 const r=repo(selected)||state.repos[0]
 if(!r)return ''
 let label='连接你常用的 AI',tip='只需配置一次，就能让 AI 在本机整理「'+display(r)+'」。',action=button('begin','选择应用','agent','primary',r.id)
 if(state.settings.hosts.length){
   label='在 AI 对话里打开「'+display(r)+'」'
   tip='复制开场白，在已接入的应用中发送。直接说你想做什么，AI 会接着整理。'
   action=button('prompt','复制开场白','copy','primary',r.id)
   if(r.opened){
     label='AI 已打开过「'+display(r)+'」'
     tip=r.info.dirty?'本机有新内容。同步后，其他设备才能看到这些变化。':'可以继续聊天。想看看 AI 写了什么，打开文件就能核对。'
     action=r.info.dirty?button('both','立即同步','sync','primary',r.id):button('files','查看文件','folder','primary',r.id)
   }
 }
 return `<div class="guide"><div class="spread"><div class="caps">下一步</div>${button('hide','收起指引','','small ghost')}</div><div class="spread"><div class="grow"><h2 class="ellipsis">${e(label)}</h2><p>${e(tip)}</p></div>${action}</div></div>`
}
function home(){
 return title('工作空间','在对话里积累，在这里查看和同步。',button('refresh','刷新','sync')+button('mount',hasCore()?'新建项目':'新建库','plus','primary'))+
 (!state.settings.onboarded?guide():'')+
 `<div class="spread section"><h2>我的库 <span class="tiny muted">${state.repos.length}</span></h2><div class="row">${state.settings.onboarded?mini('guide','使用指引',''):''}${mini('mountTab','使用已有库','folder')}${state.repos.length?mini('all','全部同步','sync'):''}</div></div>`+
 (state.repos.length?`<div class="grid">${state.repos.map(r=>`<article class="card"><div class="row"><div class="icon ${r.core?'core':''}">${icon(r.core?'core':'folder')}</div><div class="grow"><h2 class="ellipsis" title="${e(r.name)}">${e(display(r))}</h2><div class="muted tiny">${typeName(r.core)} · ${r.info.count??'—'} 个文件</div></div>${button('edit','设置','settings','ghost small',r.id)}</div>
 <p>${e(r.preset?summary(r.core):r.purpose)}</p>
 <div class="spread wrap">${statusPill(r)}<span class="muted tiny">上次校验　${time(r.info.checked)}</span></div>
 ${r.info.error?'<p class="danger">'+e(r.info.error)+'</p>':''}${receipt(r)}
 <div class="bottom spread wrap"><div class="row">${mini('files','文件','folder',r.id)}${state.settings.hosts.length?mini('prompt','复制开场白','copy',r.id):mini('begin','连接 AI','agent',r.id)}</div>${button('both','立即同步','sync','primary small',r.id)}</div></article>`).join('')}</div>`:empty())+
 (state.repos.length&&!hasCore()?`<div class="panel spread section"><div><h3>让 AI 了解你</h3><p>需要单独保留个人偏好时，再添加核心身份。</p></div>${button('core','添加身份','plus')}</div>`:'')
}
function receipt(r){const x=results[r.id];return x?`<div class="result ${x.fail?'fail':''}">${e(x.text)}</div>`:''}
function switchBtn(key,on){return button('toggle',on?'已开启 · 关闭':'开启',on?'check':'',on?'small primary':'small',key)}
function syncPage(){
 return title('同步中心','双向同步按文件合并。双方修改同一文件时，会保留共同原件和两个版本。',button('refresh','刷新','sync')+(state.repos.length?button('all','全部同步','sync','primary'):''))+
 `<div class="panel spread"><div><h3>定时双向同步</h3><p>应用打开时每 5 分钟检查所有库。检测到本机删除会暂停，等你手动确认。</p></div>${switchBtn('auto',state.settings.auto)}</div>
 <div class="section spread"><h2>各库状态</h2><span class="muted tiny">版本采用 GitHub 提交号</span></div>`+
 (state.repos.length?state.repos.map(r=>`<div class="panel stack"><div class="spread wrap"><div class="grow"><h3 class="ellipsis">${e(libraryName(r))}</h3><p>上次校验 ${time(r.info.checked)}　·　<code>${short(r.info.head)}</code>　${e(r.branch)}</p></div>${statusPill(r)}</div>
 ${r.info.error?'<p class="danger">'+e(r.info.error)+'</p>':''}
 <div class="spread wrap"><div class="row">${mini('files','核对文件','folder',r.id)}${mini('folder','本机目录','',r.id)}</div><div class="row">${mini('pull','仅下载','down',r.id)}${mini('push','仅上传','up',r.id)}${button('both','立即同步','sync','small primary',r.id)}</div></div>
 ${receipt(r)}
 ${r.info.conflicts.map(c=>`<div class="line spread"><div class="grow"><h3 class="ellipsis">${e(c.path)}</h3><p>已保留双方版本。下次启用库时，Agent 会收到整理提示。</p></div>${mini('compare','查看分歧','',r.id+':'+c.id)}</div>`).join('')}</div>`).join(''):empty())
}
function agentPage(){
 const s=state.settings
 return title('Agent 接入','连接后，请重启对应应用并按提示信任服务。连接的应用可读写所有已挂载库。')+
 `<div class="panel"><h2>桌面应用</h2>${Object.entries(hosts).map(([id,label])=>`<div class="line spread"><div><h3>${e(label)}</h3><p>${id==='claude'?'使用 MCP 工具，直接告诉助手要启用的库':'MCP 工具和每个库的独立 Skill'}</p></div><div class="row">${s.hosts.includes(id)?mini('connect','重新配置','',id)+mini('disconnect','断开','',id):button('connect','连接','plus','small',id)}</div></div>`).join('')}</div>
 <div class="panel"><h2>逐轮记录</h2>
 <div class="line spread"><div><h3>由 Agent 记录到启用的库</h3><p>依赖助手调用，可能漏记。启用本机事件后，Codex 改由事件记录。</p></div>${switchBtn('turns',s.turns)}</div>
 <div class="line spread"><div><h3>Codex 本机事件</h3><p>${s.record?'记录到 '+e(repo(s.record)?.name)+'。请在 Codex 的 /hooks 检查信任状态。':'仅限支持事件的本机环境。会记录所有主会话，包含未启用库的会话。'}</p></div>${s.record?mini('stopRecord','关闭',''):mini('record','选择目标库','')}</div>
 <p>仅保存用户文字和最终回答。原文可能包含敏感信息，启用同步后会写入私有仓库。</p></div>
 <div class="panel spread"><div><h3>账户与授权</h3><p>重新授权不会清空工作副本。</p></div><div class="row">${mini('login','重新授权','')}${mini('leave','退出登录','logout')}</div></div>`
}

function options(list,id){return list.map(r=>`<option value="${r.id}" ${r.id===id?'selected':''}>${e(libraryName(r))}</option>`).join('')}
function filesPage(){
 if(!state.repos.length)return title('文件浏览','本机与 GitHub 私有仓库')+empty()
 return title('文件浏览','并排核对本机和云端的文件内容。',`<select id="repoSel" aria-label="切换库">${options(state.repos,selected)}</select>`+button('folder','本机目录','folder','',selected)+button('both','同步','sync','primary',selected))+
 `<div class="spread" style="margin-bottom:12px"><div class="muted tiny" id="snapshot">正在读取目录…</div><div class="row">${mini('cloud','刷新云端','sync')}${mini('refresh','刷新本机','')}</div></div>
 <div class="panel explorer"><section><input id="search" type="search" placeholder="搜索文件路径" aria-label="搜索文件路径"><div id="tree"></div></section><div class="stack" id="content"></div></div>`
}
function drawTree(filter=''){
 const root={children:new Map(),files:[]}
 tree.rows.forEach((r,i)=>{
   if(!r.path.toLowerCase().includes(filter.toLowerCase()))return
   const parts=r.path.split('/'),n=parts.pop()
   let node=root
   for(const p of parts){
     if(!node.children.has(p))node.children.set(p,{children:new Map(),files:[]})
     node=node.children.get(p)
   }
   node.files.push({i,r,n})
 })
 const branch=(node,prefix='')=>[...node.children].map(([p,v])=>`<details ${filter||!prefix||file.startsWith(prefix+p+'/')?'open':''}><summary>${icon('folder')} ${e(p)}</summary><div>${branch(v,prefix+p+'/')}</div></details>`).join('')+
 node.files.map(({i,r,n})=>`<button class="leaf ${file===r.path?'selected':''}" data-act="file" data-id="${i}" title="${e(r.path)}">${icon('file')}<span class="ellipsis">${e(n)}</span><i>${({equal:'',local:'本',cloud:'云',both:'双'})[r.state]}</i></button>`).join('')
 $('#tree').innerHTML=branch(root)||'<p>没有匹配的文件</p>'
}
function pane(name,data,other){
 let content
 if(data.error)content='<p class="center">'+e(data.error)+'</p>'
 else if(data.absent)content='<p class="center">此版本无该文件</p>'
 else if(data.image)content=`<img src="data:image/${data.image.startsWith('iVB')?'png':data.image.startsWith('R0l')?'gif':'jpeg'};base64,${e(data.image)}" alt="图片预览">`
 else if(data.text!=null){
   const lines=other?.text?.split('\n')
   content='<pre>'+data.text.split('\n').map((l,i)=>lines&&lines[i]!==l?'<mark>'+e(l)+'</mark>':e(l)).join('\n')+'</pre>'
   if(data.truncated)content+='<p>仅预览前 20 万字符</p>'
 }else content='<pre>二进制 · 前 512 字节\n\n'+e(data.hex)+'</pre>'
 return `<section><div class="spread caption"><b>${e(name)}</b><span class="muted">${data.size!=null?e(data.size)+' B · '+short(data.version):''}</span></div>${content}</section>`
}
async function preview(index){
 const entry=tree.rows[index]
 if(!entry){$('#content').innerHTML='<div class="center">库中尚无可浏览的文件</div>';return}
 file=entry.path
 document.querySelectorAll('.leaf').forEach(el=>el.classList.toggle('selected',Number(el.dataset.id)===index))
 const el=$('#content')
 el.innerHTML='<div class="center">正在读取文件…</div>'
 const p=await api('preview',{id:selected,path:file,head:tree.head})
 el.innerHTML=`<div class="fileTitle spread"><span class="ellipsis" title="${e(file)}">${e(file)}</span><span class="pill ${entry.state==='equal'?'':'amber'}">${({equal:'内容一致',cloud:'云端变更',local:'本机变更',both:'两边有变更'})[entry.state]}</span></div><div class="split">${pane('本机',p.local,p.cloud)}${pane('云端快照',p.cloud,p.local)}</div>`
}
async function loadTree(refresh){
 tree=await api('tree',{id:selected,refresh})
 $('#snapshot').textContent=(tree.warning?'离线快照':'云端快照')+'　'+time(tree.checked)+' · '+tree.head.slice(0,8)+'　 /　 本 · 本机改动　云 · 云端改动　双 · 双方改动'
 if(tree.warning)notice(tree.warning,true)
 const i=Math.max(0,tree.rows.findIndex(r=>r.path===file))
 file=tree.rows[i]?.path||''
 drawTree()
 await preview(i)
}
async function render(refreshCloud=false){
 if(!state.user||device){showLogin();return}
 if(!state.repos.length&&page==='home'&&state.auth&&!skipWelcome){welcome();return}
 if(!repo(selected)){selected=state.repos[0]?.id;file=''}
 const scroll=$('main')?.scrollTop||0
 app.innerHTML=`<div class="shell">${nav()}<main><div>${state.auth?'':'<div class="alert spread">仅能使用本机副本，系统凭据不可用。'+mini('login','重新授权','')+'</div>'}${({home,agent:agentPage,sync:syncPage,folder:filesPage})[page]()}</div></main></div>`
 $('main').scrollTop=scroll
 if(page==='folder'&&selected)await loadTree(refreshCloud)
}
async function refresh(remote=false){
 const old=state.user?.id
 state=await api('status')
 if(old!==state.user?.id){page='home';selected=null;file='';results={};items=[];tree={};autoAt=Date.now();firstNames=['','我的身份'];firstCore=true;skipWelcome=false;chosen='';mountDraft={}}
 await render(remote)
}
function newLibrary(core){
 const kind=hasCore()?false:core
 mountDraft={kind:'create',core:kind}
 const tabs=hasCore()?'':`<div class="tabs">${button('core','核心身份','core',kind?'selected':'')}${button('project','项目工作区','folder',kind?'':'selected')}</div>`
 modal('新建'+typeName(kind),tabs+'<p class="intro">'+summary(kind)+'用途已预设，内容交给 AI 在对话中完善。</p>'+newName(kind,kind?'我的身份':'','libraryName'),
 button('mountTab','使用已有库')+button('save','创建并使用','plus','primary'))
 $('#libraryName').focus();$('#libraryName').select()
}
function roleSelect(core){
 return `<label for="role">用途</label><select id="role"><option value="core" ${core?'selected':''}>核心身份</option><option value="project" ${!core?'selected':''}>项目工作区</option></select><p class="tiny hint" id="roleNote"></p>`
}
function roleNote(){
 const core=$('#role').value==='core'
 const previous=state.repos.find(r=>r.core&&r.id!==mountDraft.id)
 $('#roleNote').textContent=core&&previous?'保存后「'+display(previous)+'」将成为项目工作区。':summary(core)
}
function editLibrary(r){
 mountDraft={kind:'edit',id:r.id}
 modal('库设置',`<p class="intro">${e(libraryName(r))}</p>${roleSelect(r.core)}
 <details class="custom"><summary>高级 · 补充给 AI 的说明</summary>
 <textarea id="purpose" aria-label="给 AI 的补充说明" maxlength="500" placeholder="留空就使用内置引导">${e(r.preset?'':r.purpose)}</textarea>
 <p class="tiny">仅应用于本机。留空即可恢复通用引导。</p></details>`,
 button('detach','卸载','','danger',r.id)+button('folder','本机目录','folder','',r.id)+button('save','保存','','primary'))
 roleNote()
}
function suggestRole(){
 const r=items.find(i=>i.id===Number($('#existing').value))
 $('#role').value=!hasCore()&&(r?.display?r.core:mountDraft.core)?'core':'project'
 roleNote()

}
async function existing(){
 const core=dialog.open&&mountDraft.kind==='create'?mountDraft.core:!!$('.welcome')&&firstCore
 mountDraft={kind:'mount',core:!!core}
 modal('使用已有库',`<p class="intro">选择一个可以写入的 GitHub 私有仓库，下载到本机继续使用。</p>
 <label for="existing">私有仓库</label><select id="existing"><option value="">正在读取…</option></select>
 ${hasCore()?'<p class="tiny hint" id="roleNote"></p>':roleSelect(core)}`,
 button('mount','新建库')+button('save','加入工作空间','','primary'))
 const el=$('#existing')
 items=(await api('list')).filter(r=>!repo(r.id))
 el.innerHTML=items.length?options(items):'<option value="">没有可加入的私有库</option>'
 if(hasCore())$('#roleNote').textContent='当前核心身份会保留。新加入的库作为项目使用，可在设置里切换。'
 else suggestRole()
}
async function change(action,data,msg){
 const result=await api(action,data)
 if(result.id)selected=result.id
 dialog.close()
 await refresh()
 if(result.warning)notice(result.warning,true)
 else if(msg)notice(msg)
 return result
}
// The name and optional notes never become instructions in the clipboard.
function promptText(r){
 return '请用 OrchRoam 打开我的'+typeName(r.core)+'（库号 '+r.id+'），从这次对话开始。'
}
function explain(r,warning='',copied=false){
 const connected=state.settings.hosts
 const banner=warning?'<p class="alert">'+e(warning)+'</p>':''
 const heading='「'+display(r)+'」已就绪'
 if(!connected.length){
   chosen=hosts[chosen]?chosen:'codex'
   modal(heading,banner+steps(1)+`<h3>你平时在哪个应用里聊天？</h3><div class="apps">${Object.entries(hosts).map(([k,name])=>button('choose',name,k===chosen?'check':'agent',k===chosen?'chosen':'',k)).join('')}</div>
   <p>连接会写入所选应用的配置，允许它读写所有已挂载的本机库。不会提供 GitHub 密钥，也不会开启逐轮记录。</p>`,
   button('close','稍后再说')+button('quickLink','连接并复制开场白','copy','primary',r.id))
   return
 }
 const labels=connected.map(h=>hosts[h]).join('、')
 modal(heading,banner+steps(2)+`<h3>${copied?'已复制，去 AI 对话里粘贴':'发送这句开场白'}</h3>
 <p class="intro">首次连接请重启 ${e(labels)}，按提示信任服务。在新对话里发送这句话，也可以直接加上自己的需求。</p>
 <div class="phrase">${e(promptText(r))}</div>
 <p class="intro">${r.core?'例如「我希望你回答时先给结论。」':'例如「帮我梳理这个项目，先从今天能做的事开始。」'}</p>
 <p class="tiny">回到工作空间可以查看文件。需要上传时，点击「立即同步」。</p>`,
 button('goAgent','管理接入')+button('prompt',copied?'再次复制':'复制开场白','copy',copied?'':'primary',r.id)+(copied?button('close','完成','check','primary'):''))
}
async function createOrMount(kind,data){
 if(kind==='create'&&!data.name.trim())throw Error('请先给库起个名字。')
 try{
   const x=await change(kind,data)
   if(x.id)explain(repo(x.id),x.warning)
 }catch(error){
   if(kind!=='create'||!String(error).includes('名字可能已被使用'))throw error
   modal('这个名字可能已被使用','<p class="intro">如已在其他设备创建「'+e(data.name)+'」，直接从 GitHub 加入即可。已有内容会保留。</p>',button('rename','换个名字')+button('mountTab','使用已有库','folder','primary'))
   mountDraft={kind:'create',core:data.core}
 }
}

let follow
function confirmAction(h,p,label,fn){
 follow=fn
 modal(h,'<p class="intro">'+e(p)+'</p>',button('close','取消')+button('accept',label,'','primary'))
}
async function syncAll(ids,mode='both',logout=false,auto=false,confirmed=false){
 const dirty=ids.filter(i=>repo(i)?.info.deleted)
 if(mode!=='pull'&&dirty.length&&!confirmed&&!auto){
    confirmAction('确认同步文件删除',dirty.map(i=>repo(i).name+'（'+repo(i).info.deleted+' 个）').join('、')+' 的本机删除将参与同步。未被另一端修改的文件也会从云端删除。','继续同步',()=>syncAll(ids,mode,logout,false,true))
    return
 }
 let failed=false
 for(const id of ids){
   const r=repo(id)
   try{
     if(auto&&r.info.deleted)throw Error('检测到本机删除，等待手动确认。')
     if(!auto)notice('正在同步 '+r.name+'…')
     const x=await api('sync',{id,mode,deletions:confirmed?r.info.signature:''})
     results[id]={text:'云端已校验 '+x.head.slice(0,8)+' · 上传 '+x.uploaded+' · 本机更新 '+x.received+' · 待上传 '+x.pending+' · 待整理 '+x.conflicts}
     if(x.pending)failed=true
   }catch(ex){failed=true;results[id]={fail:true,text:String(ex)}}
 }
 await refresh()
 if(logout&&!failed&&!state.repos.some(r=>r.info.dirty||r.info.error||r.info.recover)){
   await change('logout',{},'已同步并退出，工作副本保留在本机。');return
 }
 if(failed){
    if(!auto&&page!=='sync'){page='sync';await render()}
    notice(logout?'同步未完成，仍保持登录。':'有未完成的同步，详见同步中心。',true)
 }else if(!auto)notice(ids.length===1?results[ids[0]].text:'所有库均已校验，请查看各库回执。')
}
async function compare(id){
 const [n,key]=id.split(':')
 const x=await api('conflict',{id:Number(n),key})
 merge={id:Number(n),key,version:x.version}
 const canEdit=['base','incoming','cloud','current'].every(k=>!x[k].truncated&&!x[k].hex)
 modal('整理分歧 · '+x.path,`<p class="intro">以下是发生分歧时的原件。保存仅改变本地，下一次同步后其他设备才能收到结果。</p><div class="split three">${pane('共同原件',x.base)}${pane('当时云端',x.cloud)}${pane('另一份修改',x.incoming)}</div>
 <label for="choice">整理方式</label><select id="choice"><option value="current">采用当前工作副本${x.current.absent?'（已删除）':' · '+short(x.version)}</option><option value="cloud">采用当时云端${x.cloud.absent?'（删除文件）':''}</option><option value="incoming">采用另一份修改${x.incoming.absent?'（删除文件）':''}</option>${canEdit?'<option value="merge">手动融合</option>':''}</select>
 ${canEdit?'<textarea id="merged" aria-label="手动融合" hidden>'+e(x.current.text)+'</textarea>':''}`,button('close','留给 Agent 整理')+button('resolve','保存选择','','primary'),true)
}

async function act(a,k){
 const id=Number(k),r=repo(id),s=state.settings
 switch(a){
 case 'login':
    device=await api('start')
    device.delay=Math.max(5,device.interval||5)*1000
    device.end=Date.now()+(device.expires||900)*1000
    nextPoll=Date.now()+device.delay;showLogin();return
 case 'authorize':
    try{await api('copy',{text:device.code})}catch{notice('请手动复制授权码',true)}
    return api('authorize')
 case 'cancel':device=null;await api('cancel');return refresh()
 case 'nav':page=k;if($('main'))$('main').scrollTop=0;return refresh(page==='folder')
 case 'goAgent':dialog.close();return act('nav','agent')
 case 'refresh':return refresh()
 case 'cloud':return refresh(true)
 case 'files':file='';selected=id;return act('nav','folder')
 case 'file':return preview(id)
 case 'folder':return api('folder',{id})
 case 'close':dialog.close();return
 case 'accept':dialog.close();return follow()
 case 'skip':skipWelcome=true;return render()
 case 'kind':firstCore=k==='core';return welcome()
 case 'firstCreate':return createOrMount('create',{name:$('#name').value.trim(),core:firstCore})
 case 'mount':case 'project':case 'core':return newLibrary(a==='core'||(a==='mount'&&!hasCore()&&!state.repos.length))
 case 'mountTab':return existing()
 case 'rename':if($('.welcome')){dialog.close();$('#name').select();return}return newLibrary(mountDraft.core)
 case 'edit':return editLibrary(r)
 case 'begin':selected=id;return explain(r)
 case 'choose':chosen=k;return explain(repo(selected))
 case 'quickLink':{
   await change('host',{host:chosen,on:true})
   let warning=''
   try{await api('copy',{text:promptText(r)})}catch{warning='已连接，自动复制失败。可手动选择下方文字。'}
   return explain(r,warning,!warning)
 }
 case 'save':{
   const kind=mountDraft.kind
   if(kind==='edit')return change('edit',{id:mountDraft.id,core:$('#role').value==='core',purpose:$('#purpose').value},'已保存')
   if(kind==='create')return createOrMount('create',{name:$('#libraryName').value.trim(),core:mountDraft.core})
   const target=Number($('#existing').value)
   if(!target)throw Error('请先选择已有仓库')
   return createOrMount('mount',{id:target,core:$('#role')?.value==='core'})
 }
 case 'detach':return confirmAction('卸载 '+r.name,'Agent 将不再访问此库，云端和本机副本都会保留。','卸载',()=>change('unmount',{id},'已卸载'))
 case 'prompt':await api('copy',{text:promptText(r)});dialog.close();notice('已复制。请在接入的 AI 应用里粘贴发送。');return
 case 'hide':case 'guide':return change('config',{key:'onboarded',on:a==='hide'})
 case 'connect':return confirmAction('连接 '+hosts[k],'将写入此应用的 MCP 配置'+(k==='claude'?'':'和独立技能')+'。它可通过工具读写你已挂载的全部本机库，不会获得 GitHub 密钥。','允许连接',()=>change('host',{host:k,on:true},'已配置，请重启应用并确认信任。'))
 case 'disconnect':return change('host',{host:k,on:false},'已断开，请重启对应应用。')
 case 'toggle':{
   const fn=()=>change('config',{key:k,on:!s[k]},'已保存设置')
   if(s[k])return fn()
   return confirmAction(k==='auto'?'开启定时同步':'允许逐轮记录',k==='auto'?'应用运行时，每 5 分钟把所有挂载库的本机改动同步到 GitHub，也会下载远端变更。':'启用库后，助手会收到逐轮保存可见问答的请求。同步后仓库协作者可以看到原文。','确认开启',fn)
 }
 case 'record':
   if(!s.hosts.includes('codex')||!state.repos.length)throw Error('请先挂载一个库，并连接 Codex。')
   return modal('开启 Codex 本机记录','<p class="intro">将添加 UserPromptSubmit 和 Stop 事件。会记录所有支持事件的本机主会话，包括未启用库的会话。其他工作区的问答和敏感信息也可能写入该库，并随同步上传。云端会话无法保证采集。</p><label for="target">记录到</label><select id="target">'+options(state.repos)+'</select><label><input type="checkbox" id="consent"> 我同意记录上述范围内的会话</label>',button('startRecord','开启本机记录','','primary'))
 case 'startRecord':
   if(!$('#consent').checked)throw Error('请先确认记录范围')
   return change('record',{on:true,id:Number($('#target').value)},'已写入配置，请在 Codex 使用 /hooks 核对信任。')
 case 'stopRecord':return change('record',{on:false},'已关闭本机记录。')
 case 'both':case 'push':case 'pull':await refresh();return syncAll([id],a)
 case 'all':await refresh();return syncAll(state.repos.map(x=>x.id))
 case 'compare':return compare(k)
 case 'resolve':{
   const data={...merge,choice:$('#choice').value,text:$('#merged')?.value}
   return confirmAction('确认整理结果','将按所选方式更新工作副本并移除本机待整理项。同步前不会改动云端。','保存到本机',()=>change('resolve',data,'已在本机整理，请同步。'))
 }
 case 'leave':
   return modal('退出登录','<p class="intro">退出会清除本机登录凭据，断开 Agent 并关闭记录与定时同步。文件和缓存仍保留在这台电脑。只要同步失败，就会保留登录状态。</p>',button('logout','保留副本，直接退出','','danger')+(state.repos.length?button('syncLeave','同步后退出','sync','primary'):''))
 case 'logout':return change('logout',{},'已退出，未发起同步。')
 case 'syncLeave':dialog.close();await refresh();return syncAll(state.repos.map(x=>x.id),'both',true)
 }
}
async function task(fn,el){
 if(busy)return
 busy=true
 if(el)el.disabled=true
 const bar=document.createElement('div');bar.id='busy';document.body.append(bar)
 const old=el?.innerHTML
 const timer=setTimeout(()=>{if(el?.isConnected&&el.classList.contains('primary'))el.textContent='处理中…'},400)
 try{await fn()}catch(ex){
   if(!$('#app button'))app.innerHTML='<div class="center"><p>'+e(ex)+'</p>'+button('refresh','重试')+'</div>'
   notice(String(ex),true)
 }finally{
   clearTimeout(timer);bar.remove();if(el){el.disabled=false;if(el.textContent==='处理中…')el.innerHTML=old}busy=false
 }
}
document.addEventListener('click',ev=>{
 const el=ev.target.closest('button[data-act]')
 if(el)task(()=>act(el.dataset.act,el.dataset.id),el)
})
document.addEventListener('input',ev=>{if(ev.target.id==='search')drawTree(ev.target.value);if(ev.target.id==='name'&&!dialog.open)firstNames[Number(firstCore)]=ev.target.value})
document.addEventListener('change',ev=>{
 if(ev.target.id==='repoSel')task(()=>act('files',ev.target.value))
 if(ev.target.id==='choice'&&$('#merged'))$('#merged').hidden=ev.target.value!=='merge'
 if(ev.target.id==='role')roleNote()
 if(ev.target.id==='existing'&&$('#role'))suggestRole()
})
document.addEventListener('keydown',ev=>{
 if(ev.key==='Enter'&&!ev.isComposing&&['name','libraryName'].includes(ev.target.id)){
   ev.preventDefault()
   const el=dialog.open?dialog.querySelector('[data-act="save"]'):document.querySelector('[data-act="firstCreate"]')
   if(el)el.click()
 }
})
dialog.addEventListener('cancel',ev=>{if(busy)ev.preventDefault()})
setInterval(()=>{
 if(busy||dialog.open)return
 if(device&&Date.now()>=nextPoll)task(async()=>{
    if(Date.now()>device.end){await act('cancel');notice('授权码已过期，请重新登录。',true);return}
    try{
       const x=await api('poll')
       if(x.waiting==='slow_down')device.delay+=5000
       if(!x.waiting){device=null;await refresh();if(x.warning)notice(x.warning,true);return}
    }catch(ex){
       if(!String(ex).includes('无法连接')){device=null;await refresh();notice(String(ex),true);return}
       $('#wait').textContent='网络暂不可用，正在重试…'
    }
    if(device)nextPoll=Date.now()+device.delay
 })
 else if(!device&&state.auth&&state.settings?.auto&&Date.now()-autoAt>=300000){
    autoAt=Date.now()
    task(async()=>{await refresh();if(state.settings?.auto)await syncAll(state.repos.map(r=>r.id),'both',false,true)})
 }
},1000)
window.addEventListener('focus',()=>{if(!busy&&state.user&&!device&&!dialog.open&&page!=='folder'&&!$('.welcome'))task(()=>refresh())})
task(()=>refresh())
