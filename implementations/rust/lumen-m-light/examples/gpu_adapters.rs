//! Lista los adaptadores wgpu de la máquina (para decidir R7 vs R8).
//! cargo run --release --features gpu --example gpu_adapters
use wgpu::InstanceDescriptor;

fn main() {
    let mut desc = InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::all();
    let instance = wgpu::Instance::new(desc);
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    println!("adapters: {}", adapters.len());
    for (i, a) in adapters.iter().enumerate() {
        let info = a.get_info();
        let l = a.limits();
        println!(
            "{i}: name={:?} type={:?} backend={:?} driver={:?} vendor=0x{:x} device=0x{:x} max_buffer_mb={} max_wg={:?}",
            info.name,
            info.device_type,
            info.backend,
            info.driver_info,
            info.vendor,
            info.device,
            l.max_buffer_size / (1024 * 1024),
            l.max_compute_workgroups_per_dimension
        );
    }
}
