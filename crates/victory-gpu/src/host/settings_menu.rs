//! F1 settings and F3 native performance panel.
//! Uses Larp's ASCII font and the renderer's existing presentation list.
//! A changed panel receives a new immutable upload; in-flight lists keep it alive.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use super::{Host, HostList};

#[path = "menu_font.rs"]
mod font;

static BLOCKED: AtomicBool = AtomicBool::new(false);
pub(crate) fn captures_input() -> bool { BLOCKED.load(Ordering::Acquire) }

const KEYS: [i32; 8] = [0x70, 0x72, 0x1b, 0x26, 0x28, 0x25, 0x27, 0x0d];
const BG: [u8; 3] = [19, 16, 29];
const SEL: [u8; 3] = [44, 32, 63];
const PINK: [u8; 3] = [255, 74, 166];
const CYAN: [u8; 3] = [84, 220, 237];
const WHITE: [u8; 3] = [231, 224, 242];
const DIM: [u8; 3] = [164, 151, 185];
const GREEN: [u8; 3] = [84, 233, 168];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Options { fg: u8, debug: bool, compact: bool }
fn env_on(k: &str) -> bool { std::env::var(k).as_deref() == Ok("1") }
impl Options {
    fn running() -> Self {
        Self { fg: super::fg_async::mode(), debug: env_on("DEVIANT_FG_DEBUG"), compact: env_on("VICTORY_GP104_MESH_COMPACT") }
    }
    fn save(self) -> std::io::Result<()> {
        let path = std::env::var_os("DEVIANT_MENU_CONFIG")
            .map(PathBuf::from)
            .ok_or_else(|| std::io::Error::other("DEVIANT_MENU_CONFIG is not set"))?;
        let temp = path.with_extension("tmp");
        std::fs::write(&temp, format!("fg={}\ndebug={}\ncompact={}\n", self.fg, self.debug as u8, self.compact as u8))?;
        std::fs::rename(temp, path)
    }
}
fn fg_name(mode: u8) -> &'static str { match mode {1=>"FSR 2X",2=>"MVFG 2X",3=>"MVFG 3X",_=>"OFF"} }
fn on(b: bool) -> &'static str { if b { "ON" } else { "OFF" } }

#[derive(Clone, PartialEq, Eq)]
struct Row { left: String, right: String, tone: [u8; 3] }
impl Row {
    fn new(left: &str, right: impl Into<String>, tone: [u8; 3]) -> Self {
        Self { left: left.into(), right: right.into(), tone }
    }
}
#[derive(Clone, PartialEq, Eq)]
struct Picture { title: String, rows: Vec<Row>, selected: Option<usize>, foot: String, wide: bool }
struct Upload { picture: Picture, format: DXGI_FORMAT, scale: u32, w: u32, h: u32, pitch: u32, buffer: ID3D12Resource }

pub(super) struct Menu {
    open: bool, stats: bool, keys: [bool; 8], page: usize, pick: usize,
    running: Options, wanted: Options, saved: Options, message: String,
    since: Instant, count: u32, fps: f64, memory: [u64; 4], memory_known: bool,
    free: Option<u64>, fg_proxy: bool, fg_active: bool, upload: Option<Upload>, failed: bool,
    fg_last: Option<u64>, fg_rate: Option<f64>,
    native_now: Option<u64>, native_last: Option<u64>, native_rate: Option<f64>, dropped:u64, reason:&'static str,
}
impl Menu {
    pub(super) fn new() -> Self {
        let running = Options::running();
        Self { open: false, stats: false, keys: [false; 8], page: 0, pick: 0,
            running, wanted: running, saved: running, message: "Changes apply on next launch".into(),
            since: Instant::now(), count: 0, fps: 0.0, memory: [0; 4], memory_known: false,
            free: None, fg_proxy: false, fg_active: false, upload: None, failed: false,
            fg_last: None, fg_rate: None, native_now:None, native_last:None, native_rate:None, dropped:0, reason:"OFF" }
    }
    fn close(&mut self) {
        self.open = false;
        self.wanted = self.saved;
        self.message = "Changes apply on next launch".into();
    }
    fn option_count(&self) -> usize {
        match self.page { 0 => 2, 3 => 1, _ => 0 }
    }
    fn poll(&mut self) {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
        let focused = process == std::process::id();
        let held = KEYS.map(|k| unsafe { GetAsyncKeyState(k) } < 0);
        let edge: [bool; 8] = std::array::from_fn(|i| focused && held[i] && !self.keys[i]);
        self.keys = held;
        if edge[0] {
            if self.open { self.close(); } else { self.open = true; self.pick = 0; }
        }
        // The existing diagnostic F3 panel is used in diagnostic builds.
        if edge[1] && !cfg!(feature = "diagnostics") { self.stats = !self.stats; }
        if self.open {
            if edge[2] { self.close(); }
            else {
                let n = self.option_count() + 3; // page, options, save, close
                if edge[3] { self.pick = (self.pick + n - 1) % n; }
                if edge[4] { self.pick = (self.pick + 1) % n; }
                let change = edge[5] || edge[6] || edge[7];
                if change && self.pick == 0 {
                    self.page = if edge[5] { (self.page + 3) % 4 } else { (self.page + 1) % 4 };
                } else if change && self.pick <= self.option_count() {
                    match (self.page, self.pick) {
                        (0,1) => self.wanted.fg = if edge[5] {(self.wanted.fg+3)%4} else {(self.wanted.fg+1)%4},
                        (0,2) => self.wanted.debug = !self.wanted.debug,
                        (3,1) => self.wanted.compact = !self.wanted.compact,
                        _ => {}
                    }
                    self.message = "Unsaved - ENTER on SAVE FOR NEXT START".into();
                } else if edge[7] && self.pick == self.option_count()+1 {
                    match self.wanted.save() {
                        Ok(()) => { self.saved = self.wanted; self.message = "Saved - close game and use Play-FG-V8.ps1".into(); }
                        Err(e) => { self.message = "Save failed - see console.log".into(); eprintln!("F1 menu save failed: {e}"); }
                    }
                } else if edge[7] && self.pick == self.option_count()+2 { self.close(); }
            }
        }
        let releasing = BLOCKED.load(Ordering::Relaxed) && held[2..].iter().any(|&v| v);
        BLOCKED.store(focused && (self.open || releasing), Ordering::Release);
    }
    pub(super) fn async_counts(&mut self, native:u64, dropped:u64, reason:&'static str) {self.native_now=Some(native);self.dropped=dropped;self.reason=reason;}
    // The non-FG path records successful native DXGI presents too.
    pub(super) fn native_presented(&mut self) {
        self.native_now = Some(self.native_now.unwrap_or(0).saturating_add(1));
    }
    fn sample(&mut self, host: &Host, proxy: bool, active: bool, generated: Option<u64>) {
        self.count += 1;
        let elapsed = self.since.elapsed();
        if elapsed < Duration::from_secs(1) { return; }
        self.fps = f64::from(self.count) / elapsed.as_secs_f64();
        self.fg_rate = if proxy { generated.zip(self.fg_last).map(|(now,before)| now.saturating_sub(before) as f64 / elapsed.as_secs_f64()) } else { Some(0.0) };
        self.fg_last = generated;
        self.native_rate=self.native_now.zip(self.native_last).map(|(a,b)|a.saturating_sub(b) as f64/elapsed.as_secs_f64());
        self.native_last=self.native_now;
        self.since = Instant::now();
        self.count = 0;
        if self.open || self.stats {
            self.fg_proxy = proxy; self.fg_active = active;
            if let Some(mem) = host.video_memory() { self.memory = mem.map(|v| v >> 20); self.memory_known = true; }
            else { self.memory_known = false; }
            self.free = crate::residency::memory_status().map(|m| m.ullAvailPhys >> 20);
        }
    }
    fn picture(&self, width: u32, height: u32, proxy: bool, active: bool) -> Picture {
        let fps = if self.fps > 0.0 { format!("{:.1}", self.fps) } else { "SAMPLING".into() };
        let mem = self.memory;
        let vram = if self.memory_known { format!("{}/{} MiB",mem[1],mem[0]) } else { "UNAVAILABLE".into() };
        let shared = if self.memory_known { format!("{}/{} MiB",mem[3],mem[2]) } else { "UNAVAILABLE".into() };
        let ram = self.free.map(|n| format!("{n} MiB")).unwrap_or_else(|| "UNAVAILABLE".into());
        let status = if proxy && matches!(self.reason,"MEMORY HOLD"|"ENGINE FAILED") { self.reason } else if active { "PRESENTED" } else if proxy { self.reason } else { "OFF" };
        let fg_rate = self.fg_rate.map(|v| format!("{v:.1}")).unwrap_or_else(|| "N/A".into());
        let native_rate=self.native_rate.map(|v|format!("{v:.1}")).unwrap_or_else(||"N/A".into());
        let total=self.native_rate.zip(self.fg_rate).map(|(n,g)|format!("{:.1}",n+g)).unwrap_or_else(||"N/A".into());
        if !self.open {
            return Picture { title: "DEVIANT V8 / LIVE STATS".into(), wide: false, selected: None,
                rows: vec![Row::new("QUEUED TITLE FPS",fps,CYAN),Row::new("VRAM USED / BUDGET",vram,WHITE),
                    Row::new("FREE SYSTEM RAM",ram,WHITE), Row::new("FG STATE",status,GREEN),Row::new("FG MODE",fg_name(self.running.fg),CYAN),
                    Row::new("NATIVE PRESENT/S",native_rate,CYAN),Row::new("FG PRESENTS/S",fg_rate,CYAN),
                    Row::new("TOTAL PRESENT/S",total,CYAN),Row::new("QUEUE DROPS",self.dropped.to_string(),DIM)],
                foot: "F3 CLOSE / DXGI PRESENTS, NOT SCANOUT".into() };
        }
        let names = ["FRAME GENERATION", "MEMORY", "DISPLAY AND INFO", "ADVANCED"];
        let mut rows = vec![Row::new("PAGE",format!("< {} >",names[self.page]),PINK)];
        match self.page {
            0 => {
                rows.push(Row::new("FRAME GENERATION MODE",format!("< {} > NEXT",fg_name(self.wanted.fg)),CYAN));
                rows.push(Row::new("FSR DEBUG LINES",format!("< {} > NEXT",on(self.wanted.debug)),CYAN));
            }
            3 => rows.push(Row::new("GP104 MESH COMPACT",format!("< {} > NEXT",on(self.wanted.compact)),CYAN)),
            _ => {}
        }
        rows.push(Row::new("SAVE FOR NEXT START","ENTER",CYAN));
        rows.push(Row::new("CLOSE MENU (DISCARD UNSAVED)","ENTER",PINK));
        rows.push(Row::new("-----------------------------------------------------------","",DIM));
        match self.page {
            0 => {
                rows.push(Row::new("RUNNING REQUEST",fg_name(self.running.fg),WHITE));
                rows.push(Row::new("ASYNC FG PRESENTER",on(proxy),WHITE));
                rows.push(Row::new("LAST FG STATE",status,GREEN));
                rows.push(Row::new("NATIVE PRESENT/S",native_rate,CYAN));
                rows.push(Row::new("FG PRESENTS/S",fg_rate,CYAN));
                rows.push(Row::new("TOTAL PRESENT/S",total,CYAN));
                rows.push(Row::new("QUEUE DROPS",self.dropped.to_string(),DIM));
                rows.push(Row::new("DISPLAYED FPS","NOT VERIFIED",DIM));
            }
            1 => {
                rows.push(Row::new("VRAM USED / BUDGET",vram,WHITE));
                rows.push(Row::new("SHARED USED / BUDGET",shared,WHITE));
                rows.push(Row::new("FREE SYSTEM RAM",ram,WHITE));
                rows.push(Row::new("PROFILE","MEMORYPERF",DIM));
            }
            2 => {
                rows.push(Row::new("QUEUED TITLE FPS",fps,WHITE));
                rows.push(Row::new("SWAP CHAIN SIZE",format!("{width}x{height}"),WHITE));
                rows.push(Row::new("DISPLAYED FPS","NOT VERIFIED",DIM));
                rows.push(Row::new("F3","TOGGLE LIVE STATS",CYAN));
            }
            _ => {
                rows.push(Row::new("RUNNING MESH COMPACT",on(self.running.compact),WHITE));
                rows.push(Row::new("PROFILE","MEMORYPERF",DIM));
                rows.push(Row::new("FG STABILITY","EXPERIMENTAL",PINK));
            }
        }
        Picture { title: "DEVIANT SETTINGS / PASCAL".into(), rows, selected: Some(self.pick), foot: self.message.clone(), wide: true }
    }
    pub(super) fn draw(&mut self, host: &Host, list: &HostList, back: &ID3D12Resource,
        (width,height): (u32,u32), format: DXGI_FORMAT, proxy: bool, active: bool, generated: Option<u64>) {
        // First port intentionally supports the known SDR swap chain formats only.
        if self.failed || !matches!(format, DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM) || width < 400 || height < 220 {
            self.close(); BLOCKED.store(false, Ordering::Release); self.upload = None; return;
        }
        self.poll();
        self.sample(host, proxy, active, generated);
        if !self.open && !self.stats { self.upload = None; return; }
        let picture = self.picture(width,height,self.fg_proxy,self.fg_active);
        // 5x9 at small output; 10x18 at normal output.
        let scale = if width >= 820 && height >= 420 { 2 } else { 1 };
        if self.upload.as_ref().is_none_or(|u| u.picture != picture || u.format != format || u.scale != scale) {
            self.upload = Upload::new(host, picture, format, scale);
            if self.upload.is_none() {
                self.failed = true; self.close(); BLOCKED.store(false, Ordering::Release);
                eprintln!("F1 menu: upload allocation failed; disabled for this run");
            }
        }
        self.draw_cached(list, back, (width,height), format);
    }
    // Same immutable overlay is composited on the generated image, without polling keys twice.
    pub(super) fn draw_cached(&self, list: &HostList, back: &ID3D12Resource,
        (width,height): (u32,u32), format: DXGI_FORMAT) {
        let Some(u) = self.upload.as_ref() else { return; };
        let x = if self.open { width.saturating_sub(u.w)/2 } else { 4 };
        let y = if self.open { height.saturating_sub(u.h)/2 } else { 4 };
        let part = D3D12_BOX { left:0, top:0, front:0, right:u.w.min(width-x), bottom:u.h.min(height-y), back:1 };
        // Keep immutable pixels alive until this list is reset after its flight.
        list.keep(&u.buffer);
        unsafe {
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&u.buffer),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset:0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format:format, Width:u.w, Height:u.h, Depth:1, RowPitch:u.pitch } }
                }
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(back), Type:D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex:0 }
            };
            list.list.CopyTextureRegion(&to,x,y,0,&from,Some(&part));
        }
    }
}
impl Drop for Menu {
    fn drop(&mut self) { BLOCKED.store(false, Ordering::Release); }
}

struct Canvas { data: Vec<u8>, pitch: usize, w: u32, h: u32, bgra: bool }
impl Canvas {
    fn px(&mut self, x:u32,y:u32,c:[u8;3]) {
        if x>=self.w || y>=self.h { return; }
        let i=y as usize*self.pitch+x as usize*4;
        let [r,g,b]=c;
        self.data[i..i+4].copy_from_slice(&if self.bgra { [b,g,r,255] } else { [r,g,b,255] });
    }
    fn rect(&mut self,x:u32,y:u32,w:u32,h:u32,c:[u8;3]) {
        for yy in y..(y+h).min(self.h) { for xx in x..(x+w).min(self.w) { self.px(xx,yy,c); } }
    }
    fn text(&mut self,x:u32,y:u32,text:&str,c:[u8;3],s:u32,max:usize) {
        for (i,ch) in text.chars().take(max).enumerate() {
            let glyph=font::glyph(ch);
            for yy in 0..9*s { for xx in 0..5*s {
                if glyph[(yy*2/s) as usize][(xx*2/s) as usize] {
                    self.px(x+i as u32*6*s+xx,y+yy,c);
                }
            }}
        }
    }
}
impl Upload {
    fn new(host:&Host,picture:Picture,format:DXGI_FORMAT,scale:u32)->Option<Self> {
        let w=if picture.wide { 398*scale } else { 316*scale };
        let h=(36+picture.rows.len() as u32*12+20)*scale;
        let pitch=(w*4).next_multiple_of(256);
        let mut c=Canvas{data:vec![0;pitch as usize*h as usize],pitch:pitch as usize,w,h,bgra:format==DXGI_FORMAT_B8G8R8A8_UNORM};
        c.rect(0,0,w,h,BG);
        for x in 0..w {
            let t=x as f32/w as f32;
            let col=std::array::from_fn(|i| (PINK[i] as f32*(1.0-t)+CYAN[i] as f32*t) as u8);
            c.rect(x,0,1,2*scale,col);
        }
        c.text(7*scale,8*scale,&picture.title,WHITE,scale,60);
        let instruction=if picture.wide {"F1/ESC CLOSE   ARROWS PICK/CHANGE   ENTER"} else {"NATIVE PRESENT RATE"};
        c.text(7*scale,20*scale,instruction,DIM,scale,60);
        for (i,row) in picture.rows.iter().enumerate() {
            let y=(34+i as u32*12)*scale;
            if picture.selected==Some(i) {
                c.rect(3*scale,y-scale,w-6*scale,12*scale,SEL);
                c.rect(3*scale,y-scale,2*scale,12*scale,PINK);
            }
            c.text(8*scale,y,&row.left,WHITE,scale,29);
            c.text(if picture.wide { 192*scale } else { 150*scale },y,&row.right,row.tone,scale,if picture.wide {33} else {26});
        }
        c.text(7*scale,h-14*scale,&picture.foot,CYAN,scale,if picture.wide {63} else {50});
        let (buffer,mapped)=host.upload_buffer(c.data.len() as u64)?;
        unsafe { std::ptr::copy_nonoverlapping(c.data.as_ptr(),mapped,c.data.len()); }
        Some(Self { picture,format,scale,w,h,pitch,buffer })
    }
}
