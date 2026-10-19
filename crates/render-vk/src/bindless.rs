//! The bindless texture table of the modern tier (M1, `docs/CLIENT_PERF_VULKAN.md` 6.1b), used by the native entity batches (N1c).
//!
//! One descriptor set per frame in flight (set 4 of the emulator's pipeline layout) holds an array of sampled images and an array of
//! samplers. The textures a frame draws entities with are put in the arrays in the order the frame first uses them, and an entity part's
//! instance carries the two indices, so one batch (one indirect draw) can show parts with any number of textures.
//!
//! The tables are per frame, not for the run: a frame's set is written while its command buffer is being recorded (the layout has
//! `UPDATE_AFTER_BIND`), and the set is not in use by the GPU then - the renderer has waited for the frame slot's fence by the time the slot
//! is recorded again, as it has for the emulator's rings. So there is no slot to retire when a texture is replaced or deleted: a texture with
//! another image (or another generation of its name) is simply a new entry, and the frame's next table starts empty.

use std::hash::Hash;

use ash::vk;

use crate::caps::BINDLESS_IMAGES;
use crate::device::Device;
use crate::emu::pipeline::FxMap;
use crate::emu::texture::SamplerKey;
use crate::error::{VkCtx, VkError};

/// Entries of a frame's sampler table (a sampler is one of the `SamplerKey` combinations: 2 x 2 filters, 3 x 3 wraps = 36).
pub const BINDLESS_SAMPLERS: u32 = 64;

/// Dense indices handed out in the order the keys are first seen, up to a capacity.
pub struct SlotTable<K> {
    map: FxMap<K, u32>,
    cap: u32,
}

impl<K: Hash + Eq> SlotTable<K> {
    pub fn new(cap: u32) -> SlotTable<K> {
        SlotTable { map: FxMap::default(), cap }
    }

    /// Forgets every key (the next frame of the slot starts over).
    pub fn clear(&mut self) {
        self.map.clear();
    }

    pub fn len(&self) -> u32 {
        self.map.len() as u32
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The index of `key` and whether it is new (its entry has to be written), or `None` for a new key when the table is full.
    pub fn slot(&mut self, key: K) -> Option<(u32, bool)> {
        if let Some(&i) = self.map.get(&key) {
            return Some((i, false));
        }
        let i = self.map.len() as u32;
        if i >= self.cap {
            return None;
        }
        self.map.insert(key, i);
        Some((i, true))
    }
}

/// An image of the table: a texture name (0 = the white texel's own entry) and the generation of the image behind it.
pub type ImageKey = (u32, u64);

/// The Vulkan side: the set layout (set 4), the pool and the frames' sets, with the index tables of each frame.
pub struct Bindless {
    pub layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    sets: Vec<vk::DescriptorSet>,
    images: Vec<SlotTable<ImageKey>>,
    samplers: Vec<SlotTable<SamplerKey>>,
}

impl Bindless {
    /// The layout and one set for each of `frames` frames in flight.
    pub fn new(device: &Device, frames: usize) -> Result<Bindless, VkError> {
        let raw = device.raw();
        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .descriptor_count(BINDLESS_IMAGES)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .descriptor_count(BINDLESS_SAMPLERS)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        // (partially bound: only the entries a frame wrote are valid; update after bind: a table grows while its frame is recorded)
        let flags = [vk::DescriptorBindingFlags::PARTIALLY_BOUND | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND; 2];
        let mut binding_flags = vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&flags);
        let layout = unsafe {
            raw.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default()
                    .flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL)
                    .bindings(&bindings)
                    .push_next(&mut binding_flags),
                None,
            )
        }
        .ctx("vkCreateDescriptorSetLayout")?;
        let sizes = [
            vk::DescriptorPoolSize { ty: vk::DescriptorType::SAMPLED_IMAGE, descriptor_count: BINDLESS_IMAGES * frames as u32 },
            vk::DescriptorPoolSize { ty: vk::DescriptorType::SAMPLER, descriptor_count: BINDLESS_SAMPLERS * frames as u32 },
        ];
        let pool = match unsafe {
            raw.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
                    .max_sets(frames as u32)
                    .pool_sizes(&sizes),
                None,
            )
        } {
            Ok(p) => p,
            Err(e) => {
                unsafe { raw.destroy_descriptor_set_layout(layout, None) };
                return Err(VkError::Vk("vkCreateDescriptorPool", e));
            }
        };
        let layouts = vec![layout; frames];
        let sets = match unsafe { raw.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&layouts)) } {
            Ok(s) => s,
            Err(e) => {
                unsafe {
                    raw.destroy_descriptor_pool(pool, None);
                    raw.destroy_descriptor_set_layout(layout, None);
                }
                return Err(VkError::Vk("vkAllocateDescriptorSets", e));
            }
        };
        Ok(Bindless {
            layout,
            pool,
            sets,
            images: (0..frames).map(|_| SlotTable::new(BINDLESS_IMAGES)).collect(),
            samplers: (0..frames).map(|_| SlotTable::new(BINDLESS_SAMPLERS)).collect(),
        })
    }

    /// Frame slot `slot` is recorded again: its tables start empty (the entries written before are not read by anything).
    pub fn begin_frame(&mut self, slot: usize) {
        if let (Some(i), Some(s)) = (self.images.get_mut(slot), self.samplers.get_mut(slot)) {
            i.clear();
            s.clear();
        }
    }

    /// The set of frame slot `slot`.
    pub fn set(&self, slot: usize) -> vk::DescriptorSet {
        self.sets[slot]
    }

    /// Entries in the frame slot's image table.
    pub fn image_count(&self, slot: usize) -> u32 {
        self.images.get(slot).map_or(0, SlotTable::len)
    }

    /// The index of image `key` in the frame slot's table; a new one is written (`view`). `None` when the table is full.
    pub fn image(&mut self, device: &Device, slot: usize, key: ImageKey, view: vk::ImageView) -> Option<u32> {
        let (i, new) = self.images.get_mut(slot)?.slot(key)?;
        if new {
            let info = [vk::DescriptorImageInfo::default().image_view(view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let write = vk::WriteDescriptorSet::default()
                .dst_set(self.sets[slot])
                .dst_binding(0)
                .dst_array_element(i)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .image_info(&info);
            // SAFETY: the frame slot's set is not in use by the GPU (see the module comment) and the layout allows the update while recording
            unsafe { device.raw().update_descriptor_sets(&[write], &[]) };
        }
        Some(i)
    }

    /// The index of sampler `key` in the frame slot's table; a new one is written (`sampler`). `None` when the table is full.
    pub fn sampler(&mut self, device: &Device, slot: usize, key: SamplerKey, sampler: vk::Sampler) -> Option<u32> {
        let (i, new) = self.samplers.get_mut(slot)?.slot(key)?;
        if new {
            let info = [vk::DescriptorImageInfo::default().sampler(sampler)];
            let write = vk::WriteDescriptorSet::default()
                .dst_set(self.sets[slot])
                .dst_binding(1)
                .dst_array_element(i)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .image_info(&info);
            // SAFETY: as in `image`
            unsafe { device.raw().update_descriptor_sets(&[write], &[]) };
        }
        Some(i)
    }

    /// Releases the objects (the device is idle).
    pub fn destroy(&mut self, device: &Device) {
        let raw = device.raw();
        // SAFETY: nothing uses them any more; destroying the pool frees its sets
        unsafe {
            raw.destroy_descriptor_pool(self.pool, None);
            raw.destroy_descriptor_set_layout(self.layout, None);
        }
        self.sets.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_are_handed_out_in_first_use_order_and_stay() {
        let mut t = SlotTable::new(8);
        assert!(t.is_empty());
        assert_eq!(t.slot(30u32), Some((0, true)));
        assert_eq!(t.slot(10), Some((1, true)));
        assert_eq!(t.slot(20), Some((2, true)));
        // a key seen again keeps its index and is not new
        assert_eq!(t.slot(10), Some((1, false)));
        assert_eq!(t.slot(30), Some((0, false)));
        assert_eq!(t.len(), 3);
        assert!(!t.is_empty());
    }

    #[test]
    fn a_full_table_refuses_a_new_key_but_still_finds_the_old_ones() {
        let mut t = SlotTable::new(2);
        assert_eq!(t.slot('a'), Some((0, true)));
        assert_eq!(t.slot('b'), Some((1, true)));
        assert_eq!(t.slot('c'), None);
        assert_eq!(t.len(), 2, "a refused key takes no place");
        assert_eq!(t.slot('b'), Some((1, false)));
        assert_eq!(t.slot('a'), Some((0, false)));
        // the exact capacity is usable, none is not
        assert_eq!(SlotTable::<u8>::new(0).slot(1), None);
        assert_eq!(SlotTable::<u8>::new(1).slot(1), Some((0, true)));
    }

    #[test]
    fn a_cleared_table_starts_over() {
        let mut t = SlotTable::new(4);
        t.slot(7u64);
        t.slot(8);
        t.clear();
        assert!(t.is_empty());
        assert_eq!(t.slot(8), Some((0, true)));
        assert_eq!(t.slot(7), Some((1, true)));
    }

    #[test]
    fn an_image_of_another_generation_is_another_entry() {
        let mut t: SlotTable<ImageKey> = SlotTable::new(4);
        assert_eq!(t.slot((5, 1)), Some((0, true)));
        assert_eq!(t.slot((5, 2)), Some((1, true)));
        assert_eq!(t.slot((6, 1)), Some((2, true)));
        assert_eq!(t.slot((5, 1)), Some((0, false)));
    }

    #[test]
    fn the_shaders_arrays_have_the_sizes_of_the_tables() {
        let text = include_str!("../shaders/parts/emu_bindless.wgsl");
        assert!(text.contains(&format!("binding_array<texture_2d<f32>, {BINDLESS_IMAGES}>")));
        assert!(text.contains(&format!("binding_array<sampler, {BINDLESS_SAMPLERS}>")));
    }

    #[test]
    fn every_sampler_key_has_a_place() {
        // 2 x 2 filters and 3 x 3 wraps
        const { assert!(BINDLESS_SAMPLERS >= 2 * 2 * 3 * 3) };
    }
}
