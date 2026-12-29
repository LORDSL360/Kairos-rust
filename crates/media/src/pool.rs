use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex, Weak};
use crate::Gpu;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Result;

struct Pool { gpu: Arc<Gpu>, width: u32, height: u32, format: DXGI_FORMAT, max: usize, state: Mutex<State> }
#[derive(Default)]
struct State { free: Vec<ID3D11Texture2D>, made: usize }

struct Lease { texture: ManuallyDrop<ID3D11Texture2D>, pool: Weak<Pool> }
impl Drop for Lease {
    fn drop(&mut self) {
        let texture = unsafe { ManuallyDrop::take(&mut self.texture) };
        if let Some(pool) = self.pool.upgrade() { pool.state.lock().unwrap_or_else(|e| e.into_inner()).free.push(texture); }
    }
}
/// A texture of a pool; back in it when the last clone is dropped (the encoder keeps one while it reads it).
#[derive(Clone)]
pub struct PoolTexture(Arc<Lease>);
impl std::ops::Deref for PoolTexture { type Target = ID3D11Texture2D; fn deref(&self) -> &ID3D11Texture2D { &self.0.texture } }

/// Render-target textures of one size and format, made as needed up to `max` and used again. An encoder may hold some
/// eight at a time (its own depth, its B pictures and the few waiting in line): give it 12.
pub struct TexturePool(Arc<Pool>);
impl TexturePool {
    pub fn new(gpu: &Arc<Gpu>, width: u32, height: u32, format: DXGI_FORMAT, max: usize) -> TexturePool {
        TexturePool(Arc::new(Pool { gpu: gpu.clone(), width, height, format, max, state: Mutex::default() }))
    }
    /// Ok(None): all `max` are in use.
    pub fn get(&self) -> Result<Option<PoolTexture>> {
        let p = &self.0;
        let mut s = p.state.lock().unwrap_or_else(|e| e.into_inner());
        let texture = match s.free.pop() {
            Some(t) => t,
            None if s.made >= p.max => return Ok(None),
            None => {
                let make = |bind: D3D11_BIND_FLAG| p.gpu.texture(p.width, p.height, p.format, D3D11_USAGE_DEFAULT, bind.0 as u32, 0, None);
                // Some drivers give video formats no shader view.
                let t = make(D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).or_else(|_| make(D3D11_BIND_RENDER_TARGET))?;
                s.made += 1;
                t
            }
        };
        Ok(Some(PoolTexture(Arc::new(Lease { texture: ManuallyDrop::new(texture), pool: Arc::downgrade(p) }))))
    }
}

/// What an encoder takes: a pool's texture (held until read) or any other (its owner must not draw on it again).
#[derive(Clone)]
pub enum Picture { Pool(PoolTexture), Raw(ID3D11Texture2D) }
impl std::ops::Deref for Picture {
    type Target = ID3D11Texture2D;
    fn deref(&self) -> &ID3D11Texture2D { match self { Picture::Pool(t) => t, Picture::Raw(t) => t } }
}
impl From<&PoolTexture> for Picture { fn from(t: &PoolTexture) -> Self { Picture::Pool(t.clone()) } }
impl From<PoolTexture> for Picture { fn from(t: PoolTexture) -> Self { Picture::Pool(t) } }
impl From<&ID3D11Texture2D> for Picture { fn from(t: &ID3D11Texture2D) -> Self { Picture::Raw(t.clone()) } }
