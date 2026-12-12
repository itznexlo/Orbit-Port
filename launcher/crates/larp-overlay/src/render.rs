//! ImGui overlay rendering with D3D12

use std::{
    mem,
    ptr,
    sync::Arc,
};

use anyhow::{Context, Result};
use imgui::{TextureId, Context as ImGuiContext};
use windows::{
    core::Interface,
    Win32::{
        Graphics::Direct3D12::{
            ID3D12CommandQueue, ID3D12Device, ID3D12GraphicsCommandList, ID3D12Resource,
            ID3D12DescriptorHeap, ID3D12RootSignature, ID3D12PipelineState,
            D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC, D3D12_COMMAND_QUEUE_FLAG_NONE,
            D3D12_DESCRIPTOR_HEAP_DESC, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_RENDER_TARGET,
            D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_GPU_DESCRIPTOR_HANDLE,
            D3D12_SHADER_RESOURCE_VIEW_DESC, D3D12_SRV_DIMENSION_TEXTURE2D,
            D3D12_ROOT_SIGNATURE_DESC, D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
            D3D12_ROOT_PARAMETER, D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            D3D12_DESCRIPTOR_RANGE, D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            D3D12_STATIC_SAMPLER_DESC, D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            D3D12_TEXTURE_ADDRESS_MODE_WRAP, D3D12_COMPARISON_FUNC_NEVER,
            D3D12_GRAPHICS_PIPELINE_STATE_DESC, D3D12_INPUT_ELEMENT_DESC,
            D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA, D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            D3D12_RENDER_TARGET_BLEND_DESC, D3D12_BLEND_ONE, D3D12_BLEND_INV_SRC_ALPHA,
            D3D12_BLEND_OP_ADD, D3D12_LOGIC_OP_NO_OP, D3D12_COLOR_WRITE_ENABLE_ALL,
            D3D12_RASTERIZER_DESC, D3D12_FILL_MODE_SOLID, D3D12_CULL_MODE_NONE,
            D3D12_DEPTH_STENCIL_DESC, D3D12_DEPTH_WRITE_MASK_ZERO,
            D3D12_DEPTH_STENCILOP_DESC, D3D12_STENCIL_OP_KEEP, D3D12_COMPARISON_FUNC_ALWAYS,
            D3D12_RECT, D3D12_VIEWPORT,
            D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            D3D12_RESOURCE_TRANSITION_BARRIER, D3D12_RESOURCE_BARRIER_FLAG_NONE,
            D3D12_TEX2D_SRV,
        },
        Graphics::Dxgi::{
            IDXGISwapChain3, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_D32_FLOAT,
            DXGI_FORMAT_R32G32B32_FLOAT, DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
        },
        Foundation::RECT,
    },
};

/// Render configuration
#[derive(Debug, Clone, Copy)]
pub struct RenderConfig {
    pub theme: crate::OverlayTheme,
    pub scale: f32,
}

/// Overlay renderer
pub struct OverlayRenderer {
    device: Option<Arc<ID3D12Device>>,
    command_queue: Option<Arc<ID3D12CommandQueue>>,
    descriptor_heap: Option<ID3D12DescriptorHeap>,
    root_signature: Option<ID3D12RootSignature>,
    pipeline_state: Option<ID3D12PipelineState>,
    vertex_buffer: Option<ID3D12Resource>,
    index_buffer: Option<ID3D12Resource>,
    font_texture: Option<ID3D12Resource>,
    font_srv_handle: Option<D3D12_CPU_DESCRIPTOR_HANDLE>,
    font_srv_gpu_handle: Option<D3D12_GPU_DESCRIPTOR_HANDLE>,
    descriptor_size: u32,
    config: RenderConfig,
}

impl OverlayRenderer {
    /// Create new overlay renderer
    pub fn new(
        device: &ID3D12Device,
        swap_chain: &IDXGISwapChain3,
        config: RenderConfig,
    ) -> Result<Self> {
        let device = Arc::new(device.clone());

        // Get command queue
        let mut desc = DXGI_SWAP_CHAIN_DESC::default();
        unsafe { swap_chain.GetDesc(&mut desc)?; }

        // Create descriptor heap for font texture
        let heap_desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: 1,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        };

        let descriptor_heap: ID3D12DescriptorHeap = unsafe {
            device.CreateDescriptorHeap(&heap_desc)?
        };

        let descriptor_size = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) };

        let cpu_handle = unsafe { descriptor_heap.GetCPUDescriptorHandleForHeapStart() };
        let gpu_handle = unsafe { descriptor_heap.GetGPUDescriptorHandleForHeapStart() };

        // Create root signature
        let root_signature = Self::create_root_signature(&device)?;

        // Create pipeline state
        let pipeline_state = Self::create_pipeline_state(&device, &root_signature)?;

        // Create font texture
        let (font_texture, font_srv_cpu, font_srv_gpu) = Self::create_font_texture(&device, &descriptor_heap, cpu_handle, gpu_handle)?;

        Ok(Self {
            device: Some(device),
            command_queue: None,
            descriptor_heap: Some(descriptor_heap),
            root_signature: Some(root_signature),
            pipeline_state: Some(pipeline_state),
            vertex_buffer: None,
            index_buffer: None,
            font_texture: Some(font_texture),
            font_srv_handle: Some(font_srv_cpu),
            font_srv_gpu_handle: Some(font_srv_gpu),
            descriptor_size,
            config,
        })
    }

    /// Create root signature for ImGui rendering
    fn create_root_signature(device: &ID3D12Device) -> Result<ID3D12RootSignature> {
        // Descriptor range for font texture
        let descriptor_range = D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: 0,
        };

        // Root parameter - descriptor table
        let root_param = D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            DescriptorTable: windows::Win32::Graphics::Direct3D12::D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: 1,
                pDescriptorRanges: &descriptor_range,
            },
            ShaderVisibility: windows::Win32::Graphics::Direct3D12::D3D12_SHADER_VISIBILITY_PIXEL,
        };

        // Static sampler
        let static_sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            BorderColor: windows::Win32::Graphics::Direct3D12::D3D12_STATIC_BORDER_COLOR_TRANSPARENT_BLACK,
            MinLOD: 0.0,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: windows::Win32::Graphics::Direct3D12::D3D12_SHADER_VISIBILITY_PIXEL,
        };

        let root_sig_desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: 1,
            pParameters: &root_param,
            NumStaticSamplers: 1,
            pStaticSamplers: &static_sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
        };

        // Serialize and create root signature
        let mut blob = ptr::null_mut();
        let mut error_blob = ptr::null_mut();

        unsafe {
            windows::Win32::Graphics::Direct3D12::D3D12SerializeRootSignature(
                &root_sig_desc,
                windows::Win32::Graphics::Direct3D12::D3D_ROOT_SIGNATURE_VERSION_1,
                &mut blob,
                &mut error_blob,
            )?;
        }

        let root_signature: ID3D12RootSignature = unsafe {
            device.CreateRootSignature(
                0,
                std::slice::from_raw_parts(
                    (*blob).GetBufferPointer() as *const u8,
                    (*blob).GetBufferSize(),
                ),
            )?
        };

        unsafe { (*blob).Release() };
        if !error_blob.is_null() {
            unsafe { (*error_blob).Release() };
        }

        Ok(root_signature)
    }

    /// Create pipeline state for ImGui rendering
    fn create_pipeline_state(
        device: &ID3D12Device,
        root_signature: &ID3D12RootSignature,
    ) -> Result<ID3D12PipelineState> {
        // Vertex shader (basic pass-through)
        let vs_code = include_bytes!("../shaders/imgui_vs.cso");
        let ps_code = include_bytes!("../shaders/imgui_ps.cso");

        // Input layout
        let input_elements = [
            D3D12_INPUT_ELEMENT_DESC {
                SemanticName: windows::core::PCSTR(b"POSITION\0".as_ptr()),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 0,
                InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            },
            D3D12_INPUT_ELEMENT_DESC {
                SemanticName: windows::core::PCSTR(b"TEXCOORD\0".as_ptr()),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 8,
                InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            },
            D3D12_INPUT_ELEMENT_DESC {
                SemanticName: windows::core::PCSTR(b"COLOR\0".as_ptr()),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                InputSlot: 0,
                AlignedByteOffset: 16,
                InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            },
        ];

        // Blend state
        let blend_desc = D3D12_RENDER_TARGET_BLEND_DESC {
            BlendEnable: TRUE,
            LogicOpEnable: FALSE,
            SrcBlend: D3D12_BLEND_ONE,
            DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ONE,
            DestBlendAlpha: D3D12_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            LogicOp: D3D12_LOGIC_OP_NO_OP,
        };

        // Rasterizer
        let rasterizer_desc = D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            FrontCounterClockwise: FALSE,
            DepthBias: 0,
            DepthBiasClamp: 0.0,
            SlopeScaledDepthBias: 0.0,
            DepthClipEnable: TRUE,
            MultisampleEnable: FALSE,
            AntialiasedLineEnable: FALSE,
            ForcedSampleCount: 0,
            ConservativeRaster: windows::Win32::Graphics::Direct3D12::D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF,
        };

        // Depth stencil (disabled)
        let depth_stencil_desc = D3D12_DEPTH_STENCIL_DESC {
            DepthEnable: FALSE,
            DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ZERO,
            DepthFunc: windows::Win32::Graphics::Direct3D12::D3D12_COMPARISON_FUNC_ALWAYS,
            StencilEnable: FALSE,
            StencilReadMask: 0,
            StencilWriteMask: 0,
            FrontFace: D3D12_DEPTH_STENCILOP_DESC {
                StencilFailOp: D3D12_STENCIL_OP_KEEP,
                StencilDepthFailOp: D3D12_STENCIL_OP_KEEP,
                StencilPassOp: D3D12_STENCIL_OP_KEEP,
                StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
            },
            BackFace: D3D12_DEPTH_STENCILOP_DESC {
                StencilFailOp: D3D12_STENCIL_OP_KEEP,
                StencilDepthFailOp: D3D12_STENCIL_OP_KEEP,
                StencilPassOp: D3D12_STENCIL_OP_KEEP,
                StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
            },
        };

        let pipeline_desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: root_signature as *const _ as *mut _,
            VS: windows::Win32::Graphics::Direct3D12::D3D12_SHADER_BYTECODE {
                pShaderBytecode: vs_code.as_ptr() as *const _,
                BytecodeLength: vs_code.len(),
            },
            PS: windows::Win32::Graphics::Direct3D12::D3D12_SHADER_BYTECODE {
                pShaderBytecode: ps_code.as_ptr() as *const _,
                BytecodeLength: ps_code.len(),
            },
            BlendState: windows::Win32::Graphics::Direct3D12::D3D12_BLEND_DESC {
                AlphaToCoverageEnable: FALSE,
                IndependentBlendEnable: FALSE,
                RenderTarget: [blend_desc; 8],
            },
            SampleMask: u32::MAX,
            RasterizerState: rasterizer_desc,
            DepthStencilState: depth_stencil_desc,
            InputLayout: windows::Win32::Graphics::Direct3D12::D3D12_INPUT_LAYOUT_DESC {
                pInputElementDescs: input_elements.as_ptr(),
                NumElements: input_elements.len() as u32,
            },
            IBStripCutValue: windows::Win32::Graphics::Direct3D12::D3D12_INDEX_BUFFER_STRIP_CUT_VALUE_DISABLED,
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            RTVFormats: [DXGI_FORMAT_R8G8B8A8_UNORM_SRGB; 8],
            DSVFormat: DXGI_FORMAT_D32_FLOAT,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            NodeMask: 0,
            CachedPSO: Default::default(),
            Flags: windows::Win32::Graphics::Direct3D12::D3D12_PIPELINE_STATE_FLAGS_NONE,
        };

        let pipeline_state: ID3D12PipelineState = unsafe {
            device.CreateGraphicsPipelineState(&pipeline_desc)?
        };

        Ok(pipeline_state)
    }

    /// Create font texture
    fn create_font_texture(
        device: &ID3D12Device,
        descriptor_heap: &ID3D12DescriptorHeap,
        cpu_handle: D3D12_CPU_DESCRIPTOR_HANDLE,
        gpu_handle: D3D12_GPU_DESCRIPTOR_HANDLE,
    ) -> Result<(ID3D12Resource, D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_GPU_DESCRIPTOR_HANDLE)> {
        // This would create the font texture from ImGui's font atlas
        // For now, return placeholder
        // In real implementation:
        // 1. Get font atlas from ImGui
        // 2. Create texture resource
        // 3. Upload font data
        // 4. Create SRV

        // Placeholder implementation
        Err(anyhow::anyhow!("Font texture creation not implemented - needs shader compilation"))
    }

    /// Render ImGui draw data
    pub fn render(
        &self,
        device: &ID3D12Device,
        back_buffer: &ID3D12Resource,
        ui: &imgui::Ui,
    ) -> Result<()> {
        // Get draw data from ImGui
        let draw_data = ui.render();

        // This is a simplified implementation
        // Real implementation would:
        // 1. Create command allocator and list
        // 2. Set up render target
        // 3. Bind pipeline state
        // 4. Set viewport/scissor
        // 5. Draw each draw list
        // 6. Execute command list
        // 7. Present

        Ok(())
    }

    /// Prepare for new frame
    pub fn new_frame(&mut self) {
        // Update buffers if needed
    }

    /// Cleanup
    pub fn shutdown(&mut self) {
        self.font_texture = None;
        self.index_buffer = None;
        self.vertex_buffer = None;
        self.pipeline_state = None;
        self.root_signature = None;
        self.descriptor_heap = None;
    }
}

impl Drop for OverlayRenderer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Simple vertex for ImGui rendering
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ImDrawVert {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    pub col: u32,
}

/// Shader bytecode would be loaded from compiled shaders
/// For now, we use placeholder constants
mod shaders {
    // These would be actual compiled shader bytecode
    // include_bytes! is used to embed the .cso files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_render_config() {
        let config = RenderConfig {
            theme: crate::OverlayTheme::AMD,
            scale: 1.0,
        };
        assert_eq!(config.theme, crate::OverlayTheme::AMD);
        assert_eq!(config.scale, 1.0);
    }
}