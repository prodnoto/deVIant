//! Bounded standalone FSR 3 presentation. Inspired by Larp's separate pacer.
//! Producer runs on the existing title submission lane; the worker owns DXGI
//! presentation and its own direct queue. No main-queue wait on the worker.
use super::*;
use std::sync::{Arc, atomic::{AtomicBool,AtomicU64},mpsc};
use std::time::{Duration,Instant};
use std::ffi::c_void;

const SLOTS:usize=2;
const COMMON:D3D12_RESOURCE_STATES=D3D12_RESOURCE_STATE_COMMON;
const SRC:D3D12_RESOURCE_STATES=D3D12_RESOURCE_STATE_COPY_SOURCE;
const DST:D3D12_RESOURCE_STATES=D3D12_RESOURCE_STATE_COPY_DEST;
const RT:D3D12_RESOURCE_STATES=D3D12_RESOURCE_STATE_RENDER_TARGET;
const PIX:D3D12_RESOURCE_STATES=D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
const READ:D3D12_RESOURCE_STATES=D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
const UAV:D3D12_RESOURCE_STATES=D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
type Size=(u32,u32,DXGI_FORMAT);
pub(super) fn mode()->u8 {
    if std::env::var_os("DEVIANT_FG_ENABLE").is_none_or(|v|v!="1") {return 0;}
    std::env::var("DEVIANT_FG_MODE").ok().and_then(|v|v.parse::<u8>().ok()).filter(|v|(1..=3).contains(v)).unwrap_or(1)
}
struct Motion {
    context: super::mvfg::Context,
    outputs: Vec<ID3D12Resource>,
    last: Option<u64>,
}
impl Motion {
    fn new(device:&ID3D12Device,size:Size,count:usize)->Result<Self,String> {
        let context=super::mvfg::Context::make([size.0,size.1],size.2,[1280,720])?;
        let mut outputs=Vec::with_capacity(count);
        for _ in 0..count {outputs.push(tex(device,size,D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,UAV).map_err(|e|e.to_string())?);}
        eprintln!("FRAMEGEN V6: Larp MVFG {}x context active; core textures estimate {} MiB (excludes history inputs/outputs)",count+1,context.memory>>20);
        Ok(Self{context,outputs,last:None})
    }
}

fn tex(device:&ID3D12Device,size:Size,flags:D3D12_RESOURCE_FLAGS,state:D3D12_RESOURCE_STATES)->windows::core::Result<ID3D12Resource>{
    let (w,h,format)=size;
    let d=D3D12_RESOURCE_DESC{Dimension:D3D12_RESOURCE_DIMENSION_TEXTURE2D,Width:w as u64,Height:h,DepthOrArraySize:1,MipLevels:1,Format:format,SampleDesc:DXGI_SAMPLE_DESC{Count:1,Quality:0},Layout:D3D12_TEXTURE_LAYOUT_UNKNOWN,Flags:flags,..Default::default()};
    let heap=D3D12_HEAP_PROPERTIES{Type:D3D12_HEAP_TYPE_DEFAULT,CreationNodeMask:1,VisibleNodeMask:1,..Default::default()};
    let mut res=None;
    unsafe{device.CreateCommittedResource(&heap,D3D12_HEAP_FLAG_NONE,&d,state,None,&mut res)?;}
    res.ok_or_else(windows::core::Error::empty)
}
unsafe fn change(list:&ID3D12GraphicsCommandList,r:&ID3D12Resource,from:D3D12_RESOURCE_STATES,to:D3D12_RESOURCE_STATES){
    if from!=to {unsafe{list.ResourceBarrier(&[transition(r,from,to)])}}
}
struct Bridge{
    dll:windows::Win32::Foundation::HMODULE, ctx:*mut c_void,
    record:unsafe extern "C" fn(*mut c_void,*mut c_void,*mut c_void,*mut c_void,*mut c_void,*mut c_void,*mut c_void,*mut c_void,u64,*const crate::resource::FrameGenParams)->u32,
    destroy:unsafe extern "C" fn(*mut c_void),
    clean:ID3D12Resource, output:ID3D12Resource,
}
impl Bridge{
    fn new(device:&ID3D12Device,size:Size)->Option<Self>{
        use windows::core::PCSTR;
        use windows::Win32::System::LibraryLoader::{LoadLibraryW,GetProcAddress};
        let clean=tex(device,size,D3D12_RESOURCE_FLAG_NONE,READ).ok()?;
        let output=tex(device,size,D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,UAV).ok()?;
        unsafe{
            let dll=LoadLibraryW(w!("C:\\Games\\deVIant-FG-V6\\bridge\\framegen_async.dll")).ok()?;
            let f=(||{
                let create:unsafe extern "C" fn()->*mut c_void=std::mem::transmute(GetProcAddress(dll,PCSTR(b"fg_manual_create\0".as_ptr()))?);
                let record=std::mem::transmute(GetProcAddress(dll,PCSTR(b"fg_async_record\0".as_ptr()))?);
                let destroy=std::mem::transmute(GetProcAddress(dll,PCSTR(b"fg_manual_destroy\0".as_ptr()))?);
                let ctx=create(); if ctx.is_null(){return None;}
                Some(Self{dll,ctx,record,destroy,clean,output})
            })();
            if f.is_none(){let _=windows::Win32::Foundation::FreeLibrary(dll);}
            f
        }
    }
}
impl Drop for Bridge{fn drop(&mut self){unsafe{(self.destroy)(self.ctx);let _=windows::Win32::Foundation::FreeLibrary(self.dll);}}}
#[derive(Default)]
struct Stats{native:AtomicU64,generated:AtomicU64,dropped:AtomicU64,last_fg:AtomicBool,failed:AtomicBool,late_paces:AtomicU64,pacer_sleep_us:AtomicU64,producer_wait_us:AtomicU64}
struct Job{real:ID3D12Resource,generated:Vec<ID3D12Resource>,size:Size,ready:u64,frame:u64,step:Duration,queued:Instant,fsr:bool,busy:Arc<AtomicBool>}
// All resources are owned D3D12 COM references, free-threaded.
unsafe impl Send for Job{}
struct Worker{device:ID3D12Device,queue:ID3D12CommandQueue,swap:IDXGISwapChain3,producer:ID3D12Fence,fence:ID3D12Fence,lists:Vec<(ID3D12CommandAllocator,ID3D12GraphicsCommandList)>,sent:u64,size:Size,stats:Arc<Stats>}
unsafe impl Send for Worker{}
fn wait(f:&ID3D12Fence,value:u64,device:&ID3D12Device)->bool{
    let until=Instant::now()+Duration::from_secs(5);
    loop{let n=unsafe{f.GetCompletedValue()}; if n==u64::MAX{return false;} if n>=value{return true;}
        if Instant::now()>=until || unsafe{device.GetDeviceRemovedReason()}.is_err(){return false;}
        std::thread::sleep(Duration::from_millis(1));}
}
impl Worker{
    fn show(&mut self,source:&ID3D12Resource,slot:usize)->windows::core::Result<bool>{unsafe{
        let (allocator,list)=&self.lists[slot];
        allocator.Reset()?; list.Reset(allocator,None)?;
        let back:ID3D12Resource=self.swap.GetBuffer(self.swap.GetCurrentBackBufferIndex())?;
        change(list,source,COMMON,SRC); change(list,&back,COMMON,DST);
        list.CopyResource(&back,source);
        change(list,source,SRC,COMMON); change(list,&back,DST,COMMON);
        list.Close()?;
        let cmd:ID3D12CommandList=list.cast()?;
        self.queue.ExecuteCommandLists(&[Some(cmd)]);
        self.sent+=1; self.queue.Signal(&self.fence,self.sent)?;
        let hr=self.swap.Present(1,DXGI_PRESENT(0));
        // Each image has its own allocator; the entire job is retired after its final fence.
        hr.ok()?; Ok(hr.0==0)
    }}
    fn process(&mut self,j:&Job)->windows::core::Result<()>{
        let wait_started=Instant::now();
        if !wait(&self.producer,j.ready,&self.device){return Err(windows::core::Error::empty());}
        self.stats.producer_wait_us.fetch_add(wait_started.elapsed().as_micros().min(u64::MAX as u128) as u64,Ordering::Relaxed);
        if self.size!=j.size{unsafe{self.swap.ResizeBuffers(BUFFERS,j.size.0,j.size.1,j.size.2,DXGI_SWAP_CHAIN_FLAG(0))?;}self.size=j.size;}
        self.stats.last_fg.store(false,Ordering::Relaxed);
        let begin=Instant::now();
        for (i,g) in j.generated.iter().enumerate(){
            if self.show(g,i)?{
                let n=self.stats.generated.fetch_add(1,Ordering::Relaxed)+1;
                self.stats.last_fg.store(true,Ordering::Relaxed);
                if n<=5 || n%120==0{eprintln!("FRAMEGEN V6: GENERATED_PRESENT frame={} total={n}",j.frame);}
                // Only this worker sleeps. The producer and title are free to continue.
                // Time spent queued, waiting for the producer, and in Present
                // counts toward the interval. Do not add a fresh delay to a late job.
                let elapsed=if j.fsr {j.queued.elapsed()} else {begin.elapsed()};
                let remain=(j.step*(i as u32+1)).saturating_sub(elapsed);
                if remain.is_zero(){self.stats.late_paces.fetch_add(1,Ordering::Relaxed);}
                else{
                    let sleep_started=Instant::now();
                    std::thread::sleep(remain);
                    self.stats.pacer_sleep_us.fetch_add(sleep_started.elapsed().as_micros().min(u64::MAX as u128) as u64,Ordering::Relaxed);
                }
            }
        }
        if self.show(&j.real,j.generated.len())?{self.stats.native.fetch_add(1,Ordering::Relaxed);}
        // Do not release any slot, allocator or source until all its display copies finish.
        if !wait(&self.fence,self.sent,&self.device){return Err(windows::core::Error::empty());}
        Ok(())
    }
    fn run(mut self,rx:mpsc::Receiver<Job>){
        while let Ok(job)=rx.recv(){
            if let Err(e)=self.process(&job){
                self.stats.failed.store(true,Ordering::Release);
                eprintln!("FRAMEGEN V6: presentation worker stopped: {e}; restart with FG off");
                // Unknown fence status: keep resources alive until process exit, never recycle.
                std::mem::forget(job); std::mem::forget(self); return;
            }
            job.busy.store(false,Ordering::Release);
        }
    }
}
struct Slot{list:HostList,real:ID3D12Resource,generated:Vec<ID3D12Resource>,busy:Arc<AtomicBool>,ready:u64,size:Size}
impl Slot{fn new(host:&Host,size:Size)->windows::core::Result<Self>{let list=host.new_list()?;list.close();Ok(Self{list,real:tex(&host.device,size,D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,COMMON)?,generated:Vec::new(),busy:Arc::new(AtomicBool::new(false)),ready:0,size})}}
pub(super) struct AsyncPresenter{tx:mpsc::SyncSender<Job>,producer:ID3D12Fence,sent:u64,slots:Vec<Slot>,bridge:Option<Bridge>,motion:Option<Motion>,mode:u8,bridge_fence:u64,fg_failed:bool,stats:Arc<Stats>,composer:Option<(DXGI_FORMAT,crate::compose::Composer)>,last:Instant,step:Duration,low:bool,low_since:u64,purge:bool,recovery:u32,skip_busy:u64,skip_no_input:u64,skip_memory:u64,skip_incompatible:u64,skip_warmup:u64,reason:&'static str}
impl AsyncPresenter{
    pub(super) fn requested()->bool{mode()!=0}
    pub(super) fn new(host:&Host,queue:ID3D12CommandQueue,swap:IDXGISwapChain3,size:Size)->windows::core::Result<Self>{unsafe{
        let producer:ID3D12Fence=host.device.CreateFence(0,D3D12_FENCE_FLAG_NONE)?;
        let fence=host.device.CreateFence(0,D3D12_FENCE_FLAG_NONE)?;
        let mut lists=Vec::new();
        for _ in 0..if mode()==3{3}else{2} {
            let allocator:ID3D12CommandAllocator=host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
            let list:ID3D12GraphicsCommandList=host.device.CreateCommandList(0,D3D12_COMMAND_LIST_TYPE_DIRECT,&allocator,None)?;
            list.Close()?;lists.push((allocator,list));
        }
        let stats=Arc::new(Stats::default());let worker=Worker{device:host.device.clone(),queue,swap,producer:producer.clone(),fence,lists,sent:0,size,stats:stats.clone()};
        let(tx,rx)=mpsc::sync_channel(SLOTS);
        std::thread::Builder::new().name("victory-fg-pacer".into()).spawn(move||worker.run(rx)).map_err(|_|windows::core::Error::empty())?;
        eprintln!("FRAMEGEN V6: separate presentation queue and pacer active");
        Ok(Self{tx,producer,sent:0,slots:Vec::new(),bridge:None,motion:None,mode:mode(),bridge_fence:0,fg_failed:false,stats,composer:None,last:Instant::now(),step:Duration::from_millis(50),low:false,low_since:0,purge:false,recovery:0,skip_busy:0,skip_no_input:0,skip_memory:0,skip_incompatible:0,skip_warmup:0,reason:"STARTING"})
    }}
    pub(super) fn present(&mut self,host:&Host,swap:&IDXGISwapChain3,menu:&mut settings_menu::Menu,texture:&ID3D12Resource,state:D3D12_RESOURCE_STATES,planes:Option<(&ID3D12Resource,D3D12_RESOURCE_STATES,DXGI_FORMAT,DXGI_FORMAT)>,size:Size,frame:u64)->Option<bool>{
        let input=crate::resource::fg_inputs::take();
        let complete=unsafe{self.producer.GetCompletedValue()};
        if self.stats.failed.load(Ordering::Acquire)||complete==u64::MAX{return None;}
        let now=Instant::now();let dt=now.duration_since(self.last);self.last=now;
        let count=if self.mode==3 {2usize} else {1usize};
        let target=Duration::from_secs_f64((dt.as_secs_f64()/(count+1) as f64).clamp(0.008,0.120));
        self.step=(self.step+target)/2;
        // Sample pressure with a hysteresis interval. Do not repeatedly destroy a
        // warmed context for brief fluctuations; stop capture during low pressure.
        if frame%15==0 || frame<=2 {
            let resident=self.motion.is_some()||self.bridge.is_some();
            let (ram_min,vram_min)=if self.mode==1 {(320,192)} else {(256,128)};
            let ram=available_physical_ram().map(|b|b>>20);
            let vram=host.video_memory().map(|v|v[0].saturating_sub(v[1])>>20);
            let hard=ram.is_some_and(|b|b<128)||vram.is_some_and(|b|b==0);
            let pressure=ram.is_some_and(|b|b<ram_min)||vram.is_some_and(|b|b<vram_min);
            let ready=ram.is_none_or(|b|b>=384)&&vram.is_none_or(|b|b>=256);
            let old=self.low;
            if pressure||hard||(!resident&&!ready){self.low=true;self.recovery=0;}
            else if self.low {
                if ready {self.recovery+=1;} else {self.recovery=0;}
                if self.recovery>=2 {self.low=false;}
            }
            if self.low&&!old {self.low_since=frame;}
            if self.low!=old {eprintln!("FRAMEGEN V6: memory fallback={} RAM={ram:?} local_headroom={vram:?} mode={}",self.low,self.mode);}
            // Keep warm textures during a transient hold, but latch a purge on
            // critical or sustained pressure until the recovery gate opens.
            if !self.low {self.purge=false;}
            else if hard||frame.saturating_sub(self.low_since)>=90 {self.purge=true;}
        }
        crate::resource::fg_inputs::suspend(self.low);
        let purge=self.purge||self.fg_failed;
        if purge && complete>=self.bridge_fence && (self.bridge.is_some()||self.motion.is_some()) {
            self.bridge=None;self.motion=None;
            eprintln!("FRAMEGEN V6: retired FG context after producer fence");
        }
        if purge {
            for slot in &mut self.slots {
                if !slot.busy.load(Ordering::Acquire)&&slot.ready<=complete&&!slot.generated.is_empty() {
                    slot.list.reset();slot.list.close();slot.generated.clear();
                    eprintln!("FRAMEGEN V6: trimmed idle generated slot");
                }
            }
        }
        if self.low||self.fg_failed {crate::resource::fg_inputs::trim();}
        if self.low {self.skip_memory+=1;}
        let index=match self.slots.iter().position(|s|!s.busy.load(Ordering::Acquire)&&s.ready<=complete){
            Some(i)=>i,None if self.slots.len()<SLOTS=>{self.slots.push(Slot::new(host,size).ok()?);self.slots.len()-1},
            None=>{let n=self.stats.dropped.fetch_add(1,Ordering::Relaxed)+1;if n<=5||n%120==0{eprintln!("FRAMEGEN V6: display queue full, dropped native frame={frame} total={n}");}return Some(false);}
        };
        // A format change may retire the composer only when all producer lists using it have finished.
        if self.composer.as_ref().is_some_and(|c|c.0!=size.2){if complete<self.sent{return Some(false);}self.composer=None;}
        if planes.is_some() && self.composer.is_none(){self.composer=Some((size.2,crate::compose::Composer::new(host,size.2).ok()?));}
        if self.slots[index].size!=size{self.slots[index]=Slot::new(host,size).ok()?;}
        let s=&mut self.slots[index];s.list.reset();if purge {s.generated.clear();}s.list.keep(texture);
        let list=&s.list.list;
        let (w,h,format)=size;
        let mut generated=0usize;
        if self.mode==1 && complete<self.bridge_fence && !self.low {self.skip_busy+=1;}
        if input.is_none() {self.skip_no_input+=1;}
        unsafe{
            // Real image: original game plane and original premultiplied HUD.
            if let Some((over,over_state,base_fmt,over_fmt))=planes{
                s.list.keep(over);change(list,texture,state,PIX);change(list,over,over_state,PIX);change(list,&s.real,COMMON,RT);
                if self.composer.as_mut()?.1.record(host,index*3,list,[(texture,base_fmt),(over,over_fmt)],&s.real,(w,h)).is_err(){s.list.close();return None;}
                change(list,&s.real,RT,DST);change(list,texture,PIX,state);change(list,over,PIX,over_state);
            }else{change(list,texture,state,SRC);change(list,&s.real,COMMON,DST);list.CopyResource(&s.real,texture);change(list,texture,SRC,state);}
            self.reason=if self.fg_failed{"ENGINE FAILED"}else if self.low{"MEMORY HOLD"}else if input.is_none(){"NO INPUT"}else if self.mode==1&&complete<self.bridge_fence{"FSR GPU BUSY"}else{"WARMUP / INPUT"};
            menu.async_counts(self.stats.native.load(Ordering::Relaxed),self.stats.dropped.load(Ordering::Relaxed),self.reason);
            menu.draw(host,&s.list,&s.real,(w,h),format,true,self.stats.last_fg.load(Ordering::Relaxed),Some(self.stats.generated.load(Ordering::Relaxed)));
            change(list,&s.real,DST,COMMON);
            // Verified separate scene and HUD only. Keep the HUD and menu out of both generators.
            if !self.fg_failed&&!self.low&&(self.mode!=1||complete>=self.bridge_fence)&&size==(1920,1080,DXGI_FORMAT_R8G8B8A8_UNORM){
                if let (Some((over,over_state,base_fmt,over_fmt)),Some(input))=(planes,input){
                    let p=&input.params;
                    let d=texture.GetDesc();
                    if base_fmt==DXGI_FORMAT_R8G8B8A8_UNORM && matches!(d.Format.0,27|28) && d.Width==1920 && d.Height==1080 && d.MipLevels==1 && d.DepthOrArraySize==1 && d.SampleDesc.Count==1 && (p.rw,p.rh,p.dw,p.dh)==(1280,720,1920,1080){
                        while s.generated.len()<count {
                            let Ok(g)=tex(&host.device,size,D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,COMMON) else {break};
                            s.generated.push(g);
                        }
                        if s.generated.len()==count {
                            s.list.fg_hold(input.pair.clone());
                            let mut outputs=Vec::new();
                            if self.mode==1 {
                                if self.bridge.is_none(){self.bridge=Bridge::new(&host.device,size);if self.bridge.is_none(){self.fg_failed=true;}}
                                if let Some(b)=self.bridge.as_mut(){
                                    change(list,texture,state,SRC);change(list,&b.clean,READ,DST);list.CopyResource(&b.clean,texture);change(list,&b.clean,DST,READ);change(list,texture,SRC,state);
                                    let rc=(b.record)(b.ctx,host.device.as_raw(),swap.as_raw(),list.as_raw(),b.clean.as_raw(),b.output.as_raw(),input.pair.depth.as_raw(),input.pair.motion.as_raw(),frame,p);
                                    self.bridge_fence=self.sent+1;
                                    if rc==0 {outputs.push(b.output.clone());} else if rc==1 {self.skip_warmup+=1;} else {self.fg_failed=true;eprintln!("FRAMEGEN V6: FSR failed rc={rc}");}
                                }
                            } else {
                                if self.motion.is_none(){match Motion::new(&host.device,size,count){Ok(m)=>self.motion=Some(m),Err(e)=>{eprintln!("FRAMEGEN V6: MVFG initialization failed: {e}");self.fg_failed=true;}}}
                                if let Some(m)=self.motion.as_mut(){
                                    // One ordered graphics queue owns all history and scratch.
                                    // The shader descriptors belong to this fence-retired slot.
                                    change(list,texture,state,READ);
                                    let desc=super::mvfg::Frame{depth:&input.pair.depth,vectors:&input.pair.motion,picture:texture,outputs:&m.outputs,size:[w,h],format,render:[p.rw,p.rh],vectors_scale:[p.mx,p.my],planes:[p.near_z,p.far_z],depth_inverted:p.near_z>p.far_z,reset:p.reset!=0||m.last.is_none_or(|last|last+1!=frame)};
                                    let result=m.context.generate(list,&desc,index);
                                    change(list,texture,READ,state);
                                    self.bridge_fence=self.sent+1;
                                    match result {
                                        Ok(true)=>{m.last=Some(frame);outputs.extend(m.outputs.iter().cloned());},
                                        Ok(false)=>{m.last=Some(frame);self.skip_warmup+=1;},
                                        Err(e)=>{self.fg_failed=true;eprintln!("FRAMEGEN V6: MVFG failed: {e}");}
                                    }
                                }
                            }
                            for (i,out) in outputs.iter().enumerate(){
                                let g=&s.generated[i];
                                change(list,out,UAV,PIX);change(list,over,over_state,PIX);change(list,g,COMMON,RT);
                                let result=self.composer.as_mut()?.1.record(host,index*3+i+1,list,[(out,format),(over,over_fmt)],g,(w,h));
                                change(list,out,PIX,UAV);change(list,over,PIX,over_state);change(list,g,RT,DST);
                                menu.draw_cached(&s.list,g,(w,h),format);change(list,g,DST,COMMON);
                                if result.is_err(){generated=0;break;} generated+=1;
                            }
                        }else{self.skip_memory+=1;self.reason="ALLOCATION HOLD";}
                    }else{self.skip_incompatible+=1;self.reason="FORMAT HOLD";}
                }
            }
            if generated>0{self.reason="QUEUED";}
            if self.fg_failed{self.reason="ENGINE FAILED";crate::resource::fg_inputs::disable();}
            s.list.close();
            // These are display-only commands. No title readbacks, shadow copies or deferred steps.
            // Lock only around queue submission, as Larp run_own does. No CPU/GPU wait here.
            let cmd:ID3D12CommandList=list.cast().ok()?;
            let _order=host.submitted.lock().unwrap_or_else(|e|e.into_inner());
            host.queue.ExecuteCommandLists(&[Some(cmd)]);self.sent+=1;
            if host.queue.Signal(&self.producer,self.sent).is_err(){self.stats.failed.store(true,Ordering::Release);return None;}
            host.card_sent();
        }
        s.ready=self.sent;s.busy.store(true,Ordering::Release);
        let job=Job{real:s.real.clone(),generated:s.generated[..generated].to_vec(),size,ready:self.sent,frame,step:self.step,queued:now,fsr:self.mode==1,busy:s.busy.clone()};
        if self.tx.try_send(job).is_err(){s.busy.store(false,Ordering::Release);self.stats.dropped.fetch_add(1,Ordering::Relaxed);}
        if frame%60==0{eprintln!("FRAMEGEN V6: native={} generated={} dropped={} sdk_busy={} no_input={} memory_skips={} incompatible={} warmup={} low={} fg_failed={} mode={} purge={} late_paces={} pacer_sleep_us={} producer_wait_us={}",self.stats.native.load(Ordering::Relaxed),self.stats.generated.load(Ordering::Relaxed),self.stats.dropped.load(Ordering::Relaxed),self.skip_busy,self.skip_no_input,self.skip_memory,self.skip_incompatible,self.skip_warmup,self.low,self.fg_failed,self.mode,self.purge,self.stats.late_paces.load(Ordering::Relaxed),self.stats.pacer_sleep_us.load(Ordering::Relaxed),self.stats.producer_wait_us.load(Ordering::Relaxed));}
        Some(false)
    }
}

impl Drop for AsyncPresenter {
    fn drop(&mut self) {
        let completed=unsafe{self.producer.GetCompletedValue()};
        if completed==u64::MAX || completed<self.sent {
            // A lost/stalled queue may still reference these objects. Process
            // teardown reclaims them; never destroy an in-flight SDK context.
            std::mem::forget(std::mem::take(&mut self.slots));
            if let Some(b)=self.bridge.take(){std::mem::forget(b);}
            if let Some(m)=self.motion.take(){std::mem::forget(m);}
            if let Some(c)=self.composer.take(){std::mem::forget(c);}
        }
    }
}
