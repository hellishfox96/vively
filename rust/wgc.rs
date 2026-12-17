use std::sync::mpsc::{self, Receiver};
use std::time::Duration;
use windows::{
    core::{factory, Error, Interface, Result},
    Graphics::{
        Capture::*,
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{HMODULE, HWND},
        Graphics::{Direct3D::*, Direct3D11::*, Dxgi::IDXGIDevice},
        System::WinRT::{
            Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop, RoInitialize,
            RoUninitialize, RO_INIT_MULTITHREADED,
        },
    },
};
const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
pub struct Shot {
    pub pixels: image::RgbaImage,
    pub size: (u32, u32),
}

pub fn device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut gpu, mut ctx) = (None, None);
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut gpu),
            None,
            Some(&mut ctx),
        )?;
    }
    Ok((gpu.unwrap(), ctx.unwrap()))
}

struct Capture {
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
    device: IDirect3DDevice,
    gpu: ID3D11Device,
    ctx: ID3D11DeviceContext,
    size: SizeInt32,
    staging: Option<ID3D11Texture2D>,
}
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
impl Capture {
    fn open(hwnd: HWND) -> Result<Self> {
        if !GraphicsCaptureSession::IsSupported()? {
            return Err(Error::new(
                windows::Win32::Foundation::E_NOTIMPL,
                "WGC недоступен",
            ));
        }
        let interop: IGraphicsCaptureItemInterop = factory::<GraphicsCaptureItem, _>()?;
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(hwnd)? };
        let size = item.Size()?;
        let (gpu, ctx) = device()?;
        let device: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&gpu.cast::<IDXGIDevice>()?)?.cast()? };
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, FORMAT, 2, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        session.StartCapture()?;
        Ok(Self {
            session,
            pool,
            device,
            gpu,
            ctx,
            size,
            staging: None,
        })
    }
    fn next(&mut self) -> Result<Option<Shot>> {
        let frame = match self.pool.TryGetNextFrame() {
            Ok(f) => f,
            Err(e) if e.code().is_ok() => return Ok(None),
            Err(e) => return Err(e),
        };
        let size = frame.ContentSize()?;
        if size.Width < 1 || size.Height < 1 {
            return Ok(None);
        }
        if self.size != size {
            frame.Close()?;
            self.staging = None;
            self.pool.Recreate(&self.device, FORMAT, 2, size)?;
            self.size = size;
            return Ok(None);
        }
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        unsafe {
            let src: ID3D11Texture2D = access.GetInterface()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            src.GetDesc(&mut desc);
            let (w, h) = (size.Width as u32, size.Height as u32);
            if desc.Width != w || desc.Height != h {
                return Ok(None);
            }
            if self.staging.is_none() {
                desc.Usage = D3D11_USAGE_STAGING;
                desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                desc.BindFlags = 0;
                desc.MiscFlags = 0;
                self.gpu
                    .CreateTexture2D(&desc, None, Some(&mut self.staging))?;
            }
            let staging = self.staging.as_ref().unwrap();
            self.ctx.CopyResource(staging, &src);
            let scale = (1024. / w as f32).min(640. / h as f32).min(1.);
            let mut pixels = image::RgbaImage::new(
                ((w as f32 * scale) as u32).max(1),
                ((h as f32 * scale) as u32).max(1),
            );
            let (pw, ph) = pixels.dimensions();
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            for (x, y, p) in pixels.enumerate_pixels_mut() {
                let offset =
                    (y * h / ph) as usize * map.RowPitch as usize + (x * w / pw) as usize * 4;
                let b = map.pData.cast::<u8>().add(offset);
                p.0 = [*b.add(2), *b.add(1), *b, 255];
            }
            self.ctx.Unmap(staging, 0);
            frame.Close()?;
            Ok(Some(Shot {
                pixels,
                size: (w, h),
            }))
        }
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}
pub struct Stream {
    pub frames: Receiver<Result<Shot>>,
    _lifetime: std::sync::Arc<()>,
}
pub fn start(hwnd: usize) -> Stream {
    let lifetime = std::sync::Arc::new(());
    let active = std::sync::Arc::downgrade(&lifetime);
    let (send, recv) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let run = || -> Result<()> {
            unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
            let _apt = Apartment;
            let mut cap = Capture::open(HWND(hwnd as _))?;
            while active.strong_count() != 0 {
                if let Some(shot) = cap.next()? {
                    if send.send(Ok(shot)).is_err() {
                        break;
                    }
                } else if unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::IsWindow(hwnd as _)
                } == 0
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Ok(())
        };
        if let Err(e) = run() {
            let _ = send.send(Err(e));
        }
    });
    Stream {
        frames: recv,
        _lifetime: lifetime,
    }
}
