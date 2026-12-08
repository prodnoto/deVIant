//! The default hardware adapter and the feature queries used by the runtime.

use windows::Win32::Graphics::Direct3D::{
    D3D_FEATURE_LEVEL_12_0, D3D_FEATURE_LEVEL_12_1, D3D_FEATURE_LEVEL_12_2,
};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, Result};

#[derive(Debug)]
pub struct Hardware {
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub dedicated_bytes: usize,
    pub driver: Option<String>,
    pub shader_model: Option<(u8, u8)>,
    pub waves: Option<(u32, u32)>,
    pub mesh: Option<bool>,
    pub barycentrics: Option<bool>,
    pub native_mesh: bool,
    pub rdna: bool,
    pub feature_level: &'static str,
    pub uma: Option<bool>,
    pub ray_tracing: Option<bool>,
}

impl Hardware {
    /// Opens the same default FL 12.0 adapter as the hardware runtime. No
    /// queue, swap chain, descriptors or title resources are created.
    pub fn probe() -> Result<Self> {
        let device = default_device()?;
        let adapter = adapter(&device)?;
        // SAFETY: the adapter is valid and these queries take no writable pointers.
        let (desc, driver) = unsafe {
            (
                adapter.GetDesc1()?,
                adapter
                    .CheckInterfaceSupport(&IDXGIDevice::IID)
                    .ok()
                    .map(|version| {
                        let v = version as u64;
                        format!(
                            "{}.{}.{}.{}",
                            v >> 48,
                            (v >> 32) & 0xffff,
                            (v >> 16) & 0xffff,
                            v & 0xffff
                        )
                    }),
            )
        };
        let waves = waves(&device);
        let mesh = mesh_tier(&device);
        let shader_model = (D3D_SHADER_MODEL_5_1.0..=D3D_SHADER_MODEL_6_9.0)
            .rev()
            .find_map(|request| model(&device, D3D_SHADER_MODEL(request)))
            .map(|m| ((m.0 >> 4) as u8, (m.0 & 15) as u8));
        let requested = [
            D3D_FEATURE_LEVEL_12_2,
            D3D_FEATURE_LEVEL_12_1,
            D3D_FEATURE_LEVEL_12_0,
        ];
        let mut levels = D3D12_FEATURE_DATA_FEATURE_LEVELS {
            NumFeatureLevels: requested.len() as u32,
            pFeatureLevelsRequested: requested.as_ptr(),
            MaxSupportedFeatureLevel: D3D_FEATURE_LEVEL_12_0,
        };
        let mut arch = D3D12_FEATURE_DATA_ARCHITECTURE1::default();
        let mut rt = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
        // SAFETY: the three structures and the requested feature levels are live for each query.
        let (feature_level, uma, ray_tracing) = unsafe {
            let level = device
                .CheckFeatureSupport(
                    D3D12_FEATURE_FEATURE_LEVELS,
                    (&raw mut levels).cast(),
                    size_of_val(&levels) as u32,
                )
                .ok()
                .map(|()| levels.MaxSupportedFeatureLevel);
            let uma = device
                .CheckFeatureSupport(
                    D3D12_FEATURE_ARCHITECTURE1,
                    (&raw mut arch).cast(),
                    size_of_val(&arch) as u32,
                )
                .ok()
                .map(|()| arch.UMA.as_bool());
            let rt = device
                .CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS5,
                    (&raw mut rt).cast(),
                    size_of_val(&rt) as u32,
                )
                .ok()
                .map(|()| rt.RaytracingTier != D3D12_RAYTRACING_TIER_NOT_SUPPORTED);
            let level = match level {
                Some(D3D_FEATURE_LEVEL_12_2) => "12.2",
                Some(D3D_FEATURE_LEVEL_12_1) => "12.1",
                _ => "12.0",
            };
            (level, uma, rt)
        };
        Ok(Self {
            name: String::from_utf16_lossy(
                desc.Description
                    .split(|&c| c == 0)
                    .next()
                    .unwrap_or_default(),
            ),
            vendor_id: desc.VendorId,
            device_id: desc.DeviceId,
            dedicated_bytes: desc.DedicatedVideoMemory,
            driver,
            shader_model,
            waves,
            mesh,
            barycentrics: barycentrics(&device),
            native_mesh: native_mesh(&device),
            rdna: is_rdna(Some(desc.VendorId), waves),
            feature_level,
            uma,
            ray_tracing,
        })
    }

    pub fn default_shader_options(&self) -> u32 {
        victory_shader::emit::default_shader_opt()
    }

    pub fn default_float_options(&self) -> u32 {
        victory_shader::emit::default_host_float(self.rdna, self.vendor_id == 0x10de)
    }
}

pub(crate) fn default_device() -> Result<ID3D12Device> {
    let mut device = None;
    // SAFETY: the output is a valid, initialized COM out-parameter.
    unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device)? };
    device.ok_or_else(windows::core::Error::empty)
}

fn adapter(device: &ID3D12Device) -> Result<IDXGIAdapter1> {
    // SAFETY: the LUID is read from the live device.
    unsafe {
        CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))?
            .EnumAdapterByLuid(device.GetAdapterLuid())
    }
}

pub(crate) fn vendor_id(device: &ID3D12Device) -> Option<u32> {
    // SAFETY: the descriptor belongs to this live adapter.
    unsafe { adapter(device).ok()?.GetDesc1().ok().map(|d| d.VendorId) }
}

/// Desktop GTX 1070 (GP104), the adapter this scheduling variant targets.
pub(crate) fn gtx1070(device: &ID3D12Device) -> bool {
    // SAFETY: query the live adapter by the device's LUID.
    adapter(device).and_then(|a| unsafe { a.GetDesc1() }).is_ok_and(|d| {
        (d.VendorId, d.DeviceId) == (0x10de, 0x1b81)
    })
}

pub(crate) fn is_rdna(vendor: Option<u32>, lanes: Option<(u32, u32)>) -> bool {
    vendor == Some(0x1002) && lanes == Some((32, 64))
}

pub(crate) fn waves(device: &ID3D12Device) -> Option<(u32, u32)> {
    let mut data = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
    // SAFETY: the feature ID, structure and size match.
    unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS1,
            (&raw mut data).cast(),
            size_of_val(&data) as u32,
        )
    }
    .ok()
    .map(|()| (data.WaveLaneCountMin, data.WaveLaneCountMax))
}

pub(crate) fn barycentrics(device: &ID3D12Device) -> Option<bool> {
    let mut data = D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
    // SAFETY: the feature ID, structure and size match.
    unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS3,
            (&raw mut data).cast(),
            size_of_val(&data) as u32,
        )
    }
    .ok()
    .map(|()| data.BarycentricsSupported.as_bool())
}

fn mesh_tier(device: &ID3D12Device) -> Option<bool> {
    let mut data = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
    // SAFETY: the feature ID, structure and size match.
    unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS7,
            (&raw mut data).cast(),
            size_of_val(&data) as u32,
        )
    }
    .ok()
    .map(|()| data.MeshShaderTier != D3D12_MESH_SHADER_TIER_NOT_SUPPORTED)
}

fn model(device: &ID3D12Device, requested: D3D_SHADER_MODEL) -> Option<D3D_SHADER_MODEL> {
    let mut data = D3D12_FEATURE_DATA_SHADER_MODEL {
        HighestShaderModel: requested,
    };
    // SAFETY: the feature ID, structure and size match.
    unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_SHADER_MODEL,
            (&raw mut data).cast(),
            size_of_val(&data) as u32,
        )
    }
    .ok()
    .map(|()| data.HighestShaderModel)
}

pub(crate) fn native_mesh(device: &ID3D12Device) -> bool {
    mesh_tier(device) == Some(true)
        && model(device, D3D_SHADER_MODEL_6_6).is_some_and(|sm| sm.0 >= D3D_SHADER_MODEL_6_6.0)
}
