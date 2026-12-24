//! The OpenGL ES enums that the protocol allows (ADR 0060 section 3): each
//! set is what the browser's validation lets through (the calls of M23
//! steps 5a and 5b, WebGL 2 and OpenGL ES 3.0.6). The decoder refuses
//! every other value, so the GPU process never passes an enum to the
//! driver that the browser did not check. The values are those of the
//! Khronos registry (`gl.xml`).

/// Declares an enum of OpenGL ES values with `gl` and `from_gl`.
macro_rules! protocol_enum {
    ($(#[$doc:meta])* $name:ident { $( $variant:ident = $value:literal ($gl:literal) ),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $( #[doc = concat!("`", $gl, "`")] $variant, )*
        }

        impl $name {
            /// Every value of the set.
            pub const ALL: &[$name] = &[ $( $name::$variant ),* ];

            /// The OpenGL ES value.
            pub const fn gl(self) -> u32 {
                match self {
                    $( $name::$variant => $value, )*
                }
            }

            /// The member of the set with this OpenGL ES value.
            pub fn from_gl(value: u32) -> Option<$name> {
                match value {
                    $( $value => Some($name::$variant), )*
                    _ => None,
                }
            }
        }
    };
}

protocol_enum!(
    /// The buffer targets of M23 (the pixel buffer targets are never bound,
    /// ADR 0060 section 8; the transform feedback target is not in M23,
    /// section 10) and the generic binding of `UNIFORM_BUFFER` (ADR 0180).
    BufferTarget {
        Array = 0x8892 ("ARRAY_BUFFER"),
        ElementArray = 0x8893 ("ELEMENT_ARRAY_BUFFER"),
        CopyRead = 0x8F36 ("COPY_READ_BUFFER"),
        CopyWrite = 0x8F37 ("COPY_WRITE_BUFFER"),
        Uniform = 0x8A11 ("UNIFORM_BUFFER"),
        PixelPack = 0x88EB ("PIXEL_PACK_BUFFER"),
        PixelUnpack = 0x88EC ("PIXEL_UNPACK_BUFFER"),
        TransformFeedback = 0x8C8E ("TRANSFORM_FEEDBACK_BUFFER"),
    }
);

protocol_enum!(
    /// The `usage` of `bufferData` (OpenGL ES 3.0.6 §2.10.2).
    BufferUsage {
        StreamDraw = 0x88E0 ("STREAM_DRAW"),
        StreamRead = 0x88E1 ("STREAM_READ"),
        StreamCopy = 0x88E2 ("STREAM_COPY"),
        StaticDraw = 0x88E4 ("STATIC_DRAW"),
        StaticRead = 0x88E5 ("STATIC_READ"),
        StaticCopy = 0x88E6 ("STATIC_COPY"),
        DynamicDraw = 0x88E8 ("DYNAMIC_DRAW"),
        DynamicRead = 0x88E9 ("DYNAMIC_READ"),
        DynamicCopy = 0x88EA ("DYNAMIC_COPY"),
    }
);

protocol_enum!(
    /// The capabilities of `enable` and `disable` (OpenGL ES 3.0.6 Table
    /// 6.13 and the others that WebGL 2 allows), and `DEPTH_CLAMP_EXT` of
    /// `EXT_depth_clamp` (ADR 0181).
    Capability {
        CullFace = 0x0B44 ("CULL_FACE"),
        DepthTest = 0x0B71 ("DEPTH_TEST"),
        StencilTest = 0x0B90 ("STENCIL_TEST"),
        Dither = 0x0BD0 ("DITHER"),
        Blend = 0x0BE2 ("BLEND"),
        ScissorTest = 0x0C11 ("SCISSOR_TEST"),
        PolygonOffsetFill = 0x8037 ("POLYGON_OFFSET_FILL"),
        SampleAlphaToCoverage = 0x809E ("SAMPLE_ALPHA_TO_COVERAGE"),
        SampleCoverage = 0x80A0 ("SAMPLE_COVERAGE"),
        RasterizerDiscard = 0x8C89 ("RASTERIZER_DISCARD"),
        DepthClamp = 0x864F ("DEPTH_CLAMP_EXT"),
    }
);

protocol_enum!(
    /// The factors of `blendFunc` (OpenGL ES 3.0.6 Table 4.2).
    BlendFactor {
        Zero = 0 ("ZERO"),
        One = 1 ("ONE"),
        SrcColor = 0x0300 ("SRC_COLOR"),
        OneMinusSrcColor = 0x0301 ("ONE_MINUS_SRC_COLOR"),
        SrcAlpha = 0x0302 ("SRC_ALPHA"),
        OneMinusSrcAlpha = 0x0303 ("ONE_MINUS_SRC_ALPHA"),
        DstAlpha = 0x0304 ("DST_ALPHA"),
        OneMinusDstAlpha = 0x0305 ("ONE_MINUS_DST_ALPHA"),
        DstColor = 0x0306 ("DST_COLOR"),
        OneMinusDstColor = 0x0307 ("ONE_MINUS_DST_COLOR"),
        SrcAlphaSaturate = 0x0308 ("SRC_ALPHA_SATURATE"),
        ConstantColor = 0x8001 ("CONSTANT_COLOR"),
        OneMinusConstantColor = 0x8002 ("ONE_MINUS_CONSTANT_COLOR"),
        ConstantAlpha = 0x8003 ("CONSTANT_ALPHA"),
        OneMinusConstantAlpha = 0x8004 ("ONE_MINUS_CONSTANT_ALPHA"),
    }
);

protocol_enum!(
    /// The equations of `blendEquation` and `blendEquationSeparate`
    /// (OpenGL ES 3.0.6 §4.1.7).
    BlendEquation {
        FuncAdd = 0x8006 ("FUNC_ADD"),
        Min = 0x8007 ("MIN"),
        Max = 0x8008 ("MAX"),
        FuncSubtract = 0x800A ("FUNC_SUBTRACT"),
        FuncReverseSubtract = 0x800B ("FUNC_REVERSE_SUBTRACT"),
    }
);

protocol_enum!(
    /// The comparisons of `depthFunc` and `stencilFunc` (OpenGL ES 3.0.6
    /// §4.1.4 and §4.1.5).
    CompareFunc {
        Never = 0x0200 ("NEVER"),
        Less = 0x0201 ("LESS"),
        Equal = 0x0202 ("EQUAL"),
        Lequal = 0x0203 ("LEQUAL"),
        Greater = 0x0204 ("GREATER"),
        Notequal = 0x0205 ("NOTEQUAL"),
        Gequal = 0x0206 ("GEQUAL"),
        Always = 0x0207 ("ALWAYS"),
    }
);

protocol_enum!(
    /// The faces of `cullFace` and of the `*Separate` stencil calls.
    Face {
        Front = 0x0404 ("FRONT"),
        Back = 0x0405 ("BACK"),
        FrontAndBack = 0x0408 ("FRONT_AND_BACK"),
    }
);

protocol_enum!(
    /// The orientations of `frontFace`.
    FrontFace {
        Cw = 0x0900 ("CW"),
        Ccw = 0x0901 ("CCW"),
    }
);

protocol_enum!(
    /// The actions of `stencilOp` (OpenGL ES 3.0.6 §4.1.5).
    StencilAction {
        Zero = 0 ("ZERO"),
        Invert = 0x150A ("INVERT"),
        Keep = 0x1E00 ("KEEP"),
        Replace = 0x1E01 ("REPLACE"),
        Incr = 0x1E02 ("INCR"),
        Decr = 0x1E03 ("DECR"),
        IncrWrap = 0x8507 ("INCR_WRAP"),
        DecrWrap = 0x8508 ("DECR_WRAP"),
    }
);

protocol_enum!(
    /// The targets of `hint` that OpenGL ES 3.0 has (§5.3).
    HintTarget {
        GenerateMipmap = 0x8192 ("GENERATE_MIPMAP_HINT"),
        FragmentShaderDerivative = 0x8B8B ("FRAGMENT_SHADER_DERIVATIVE_HINT"),
    }
);

protocol_enum!(
    /// The modes of `hint`.
    HintMode {
        DontCare = 0x1100 ("DONT_CARE"),
        Fastest = 0x1101 ("FASTEST"),
        Nicest = 0x1102 ("NICEST"),
    }
);

protocol_enum!(
    /// The primitive modes of the draws.
    DrawMode {
        Points = 0 ("POINTS"),
        Lines = 1 ("LINES"),
        LineLoop = 2 ("LINE_LOOP"),
        LineStrip = 3 ("LINE_STRIP"),
        Triangles = 4 ("TRIANGLES"),
        TriangleStrip = 5 ("TRIANGLE_STRIP"),
        TriangleFan = 6 ("TRIANGLE_FAN"),
    }
);

protocol_enum!(
    /// The index types of `drawElements`.
    IndexType {
        UnsignedByte = 0x1401 ("UNSIGNED_BYTE"),
        UnsignedShort = 0x1403 ("UNSIGNED_SHORT"),
        UnsignedInt = 0x1405 ("UNSIGNED_INT"),
    }
);

protocol_enum!(
    /// The types of `vertexAttribPointer` that WebGL 2 allows (no `FIXED`).
    AttribType {
        Byte = 0x1400 ("BYTE"),
        UnsignedByte = 0x1401 ("UNSIGNED_BYTE"),
        Short = 0x1402 ("SHORT"),
        UnsignedShort = 0x1403 ("UNSIGNED_SHORT"),
        Int = 0x1404 ("INT"),
        UnsignedInt = 0x1405 ("UNSIGNED_INT"),
        Float = 0x1406 ("FLOAT"),
        HalfFloat = 0x140B ("HALF_FLOAT"),
        UnsignedInt2101010Rev = 0x8368 ("UNSIGNED_INT_2_10_10_10_REV"),
        Int2101010Rev = 0x8D9F ("INT_2_10_10_10_REV"),
    }
);

impl AttribType {
    /// True for the types of `vertexAttribIPointer` (OpenGL ES 3.0.6
    /// §2.9.6: the integer types without the packed ones).
    pub fn is_integer(self) -> bool {
        matches!(
            self,
            AttribType::Byte
                | AttribType::UnsignedByte
                | AttribType::Short
                | AttribType::UnsignedShort
                | AttribType::Int
                | AttribType::UnsignedInt
        )
    }
}

protocol_enum!(
    /// The kinds of `createShader`.
    ShaderKind {
        Fragment = 0x8B30 ("FRAGMENT_SHADER"),
        Vertex = 0x8B31 ("VERTEX_SHADER"),
    }
);

protocol_enum!(
    /// The targets of `bindTexture`, `texParameteri`, `generateMipmap` and
    /// `texStorage*`.
    TextureTarget {
        Texture2d = 0x0DE1 ("TEXTURE_2D"),
        Texture3d = 0x806F ("TEXTURE_3D"),
        CubeMap = 0x8513 ("TEXTURE_CUBE_MAP"),
        Texture2dArray = 0x8C1A ("TEXTURE_2D_ARRAY"),
    }
);

protocol_enum!(
    /// The image targets of the uploads and copies (`texImage2D`,
    /// `texImage3D`, `texSubImage2D`, `copyTexSubImage*`): a 2D texture,
    /// a face of a cube map, a 3D texture or a 2D array texture.
    ImageTarget {
        Texture2d = 0x0DE1 ("TEXTURE_2D"),
        Texture3d = 0x806F ("TEXTURE_3D"),
        CubeMapPositiveX = 0x8515 ("TEXTURE_CUBE_MAP_POSITIVE_X"),
        CubeMapNegativeX = 0x8516 ("TEXTURE_CUBE_MAP_NEGATIVE_X"),
        CubeMapPositiveY = 0x8517 ("TEXTURE_CUBE_MAP_POSITIVE_Y"),
        CubeMapNegativeY = 0x8518 ("TEXTURE_CUBE_MAP_NEGATIVE_Y"),
        CubeMapPositiveZ = 0x8519 ("TEXTURE_CUBE_MAP_POSITIVE_Z"),
        CubeMapNegativeZ = 0x851A ("TEXTURE_CUBE_MAP_NEGATIVE_Z"),
        Texture2dArray = 0x8C1A ("TEXTURE_2D_ARRAY"),
    }
);

impl ImageTarget {
    /// The texture target that holds the image.
    pub fn texture_target(self) -> TextureTarget {
        match self {
            ImageTarget::Texture2d => TextureTarget::Texture2d,
            ImageTarget::Texture3d => TextureTarget::Texture3d,
            ImageTarget::Texture2dArray => TextureTarget::Texture2dArray,
            _ => TextureTarget::CubeMap,
        }
    }

    /// True for the targets of the 3D calls (`TEXTURE_3D`,
    /// `TEXTURE_2D_ARRAY`).
    pub fn is_3d(self) -> bool {
        matches!(self, ImageTarget::Texture3d | ImageTarget::Texture2dArray)
    }

    /// The cube map face (0 to 5), 0 for the other targets.
    pub fn face(self) -> u32 {
        match self {
            ImageTarget::CubeMapPositiveX
            | ImageTarget::CubeMapNegativeX
            | ImageTarget::CubeMapPositiveY
            | ImageTarget::CubeMapNegativeY
            | ImageTarget::CubeMapPositiveZ
            | ImageTarget::CubeMapNegativeZ => self.gl() - ImageTarget::CubeMapPositiveX.gl(),
            _ => 0,
        }
    }
}

protocol_enum!(
    /// The unsized internal formats of `texImage*` and `copyTexImage2D`
    /// (OpenGL ES 3.0.6 Table 3.3).
    UnsizedFormat {
        Alpha = 0x1906 ("ALPHA"),
        Rgb = 0x1907 ("RGB"),
        Rgba = 0x1908 ("RGBA"),
        Luminance = 0x1909 ("LUMINANCE"),
        LuminanceAlpha = 0x190A ("LUMINANCE_ALPHA"),
    }
);

/// The internal format of a `texImage*` record: sized or unsized.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InternalFormat {
    /// A sized internal format.
    Sized(SizedFormat),
    /// An unsized (base) internal format.
    Unsized(UnsizedFormat),
}

impl InternalFormat {
    /// The OpenGL ES value.
    pub fn gl(self) -> u32 {
        match self {
            InternalFormat::Sized(format) => format.gl(),
            InternalFormat::Unsized(format) => format.gl(),
        }
    }

    /// The format of this OpenGL ES value.
    pub fn from_gl(value: u32) -> Option<InternalFormat> {
        SizedFormat::from_gl(value)
            .map(InternalFormat::Sized)
            .or_else(|| UnsizedFormat::from_gl(value).map(InternalFormat::Unsized))
    }
}

protocol_enum!(
    /// The `textarget` of `framebufferTexture2D`.
    TextureImageTarget {
        Texture2d = 0x0DE1 ("TEXTURE_2D"),
        CubeMapPositiveX = 0x8515 ("TEXTURE_CUBE_MAP_POSITIVE_X"),
        CubeMapNegativeX = 0x8516 ("TEXTURE_CUBE_MAP_NEGATIVE_X"),
        CubeMapPositiveY = 0x8517 ("TEXTURE_CUBE_MAP_POSITIVE_Y"),
        CubeMapNegativeY = 0x8518 ("TEXTURE_CUBE_MAP_NEGATIVE_Y"),
        CubeMapPositiveZ = 0x8519 ("TEXTURE_CUBE_MAP_POSITIVE_Z"),
        CubeMapNegativeZ = 0x851A ("TEXTURE_CUBE_MAP_NEGATIVE_Z"),
    }
);

protocol_enum!(
    /// The parameters of `texParameteri` (OpenGL ES 3.0.6 Table 3.17;
    /// the swizzles and the immutable ones are not in step 5a), and
    /// `TEXTURE_MAX_ANISOTROPY_EXT` of `EXT_texture_filter_anisotropic`
    /// (ADR 0181), which travels as a float.
    TextureParameter {
        MagFilter = 0x2800 ("TEXTURE_MAG_FILTER"),
        MinFilter = 0x2801 ("TEXTURE_MIN_FILTER"),
        WrapS = 0x2802 ("TEXTURE_WRAP_S"),
        WrapT = 0x2803 ("TEXTURE_WRAP_T"),
        WrapR = 0x8072 ("TEXTURE_WRAP_R"),
        MinLod = 0x813A ("TEXTURE_MIN_LOD"),
        MaxLod = 0x813B ("TEXTURE_MAX_LOD"),
        BaseLevel = 0x813C ("TEXTURE_BASE_LEVEL"),
        MaxLevel = 0x813D ("TEXTURE_MAX_LEVEL"),
        CompareMode = 0x884C ("TEXTURE_COMPARE_MODE"),
        CompareFunc = 0x884D ("TEXTURE_COMPARE_FUNC"),
        MaxAnisotropy = 0x84FE ("TEXTURE_MAX_ANISOTROPY_EXT"),
    }
);

impl TextureParameter {
    /// True if `value` is a value of the parameter (OpenGL ES 3.0.6
    /// Table 3.17): an enum of its set, a level of at least 0, or any
    /// level of detail.
    pub fn allows(self, value: i32) -> bool {
        let value_u32 = value as u32;
        match self {
            TextureParameter::MagFilter => matches!(value_u32, 0x2600 | 0x2601),
            TextureParameter::MinFilter => matches!(value_u32, 0x2600 | 0x2601 | 0x2700..=0x2703),
            TextureParameter::WrapS | TextureParameter::WrapT | TextureParameter::WrapR => {
                matches!(value_u32, 0x2901 | 0x812F | 0x8370)
            }
            TextureParameter::MinLod | TextureParameter::MaxLod => true,
            TextureParameter::BaseLevel | TextureParameter::MaxLevel => value >= 0,
            TextureParameter::CompareMode => matches!(value_u32, 0 | 0x884E),
            TextureParameter::CompareFunc => (0x0200..=0x0207).contains(&value_u32),
            TextureParameter::MaxAnisotropy => false,
        }
    }

    /// True if the float `value` is a value of the parameter: a level of
    /// detail, or an anisotropy of at least 1
    /// (`EXT_texture_filter_anisotropic`).
    pub fn allows_float(self, value: f32) -> bool {
        match self {
            TextureParameter::MinLod | TextureParameter::MaxLod => value.is_finite(),
            TextureParameter::MaxAnisotropy => value.is_finite() && value >= 1.0,
            _ => false,
        }
    }
}

protocol_enum!(
    /// The sized internal formats of `texStorage*` (OpenGL ES 3.0.6 Tables
    /// 3.13 and 3.14), and the 8 formats of `EXT_texture_norm16` (ADR
    /// 0181). The compressed formats are [`crate::CompressedFormat`].
    SizedFormat {
        R8 = 0x8229 ("R8"),
        R8Snorm = 0x8F94 ("R8_SNORM"),
        R16f = 0x822D ("R16F"),
        R32f = 0x822E ("R32F"),
        R8ui = 0x8232 ("R8UI"),
        R8i = 0x8231 ("R8I"),
        R16ui = 0x8234 ("R16UI"),
        R16i = 0x8233 ("R16I"),
        R32ui = 0x8236 ("R32UI"),
        R32i = 0x8235 ("R32I"),
        Rg8 = 0x822B ("RG8"),
        Rg8Snorm = 0x8F95 ("RG8_SNORM"),
        Rg16f = 0x822F ("RG16F"),
        Rg32f = 0x8230 ("RG32F"),
        Rg8ui = 0x8238 ("RG8UI"),
        Rg8i = 0x8237 ("RG8I"),
        Rg16ui = 0x823A ("RG16UI"),
        Rg16i = 0x8239 ("RG16I"),
        Rg32ui = 0x823C ("RG32UI"),
        Rg32i = 0x823B ("RG32I"),
        Rgb8 = 0x8051 ("RGB8"),
        Srgb8 = 0x8C41 ("SRGB8"),
        Rgb565 = 0x8D62 ("RGB565"),
        Rgb8Snorm = 0x8F96 ("RGB8_SNORM"),
        R11fG11fB10f = 0x8C3A ("R11F_G11F_B10F"),
        Rgb9E5 = 0x8C3D ("RGB9_E5"),
        Rgb16f = 0x881B ("RGB16F"),
        Rgb32f = 0x8815 ("RGB32F"),
        Rgb8ui = 0x8D7D ("RGB8UI"),
        Rgb8i = 0x8D8F ("RGB8I"),
        Rgb16ui = 0x8D77 ("RGB16UI"),
        Rgb16i = 0x8D89 ("RGB16I"),
        Rgb32ui = 0x8D71 ("RGB32UI"),
        Rgb32i = 0x8D83 ("RGB32I"),
        Rgba8 = 0x8058 ("RGBA8"),
        Srgb8Alpha8 = 0x8C43 ("SRGB8_ALPHA8"),
        Rgba8Snorm = 0x8F97 ("RGBA8_SNORM"),
        Rgb5A1 = 0x8057 ("RGB5_A1"),
        Rgba4 = 0x8056 ("RGBA4"),
        Rgb10A2 = 0x8059 ("RGB10_A2"),
        Rgba16f = 0x881A ("RGBA16F"),
        Rgba32f = 0x8814 ("RGBA32F"),
        Rgba8ui = 0x8D7C ("RGBA8UI"),
        Rgba8i = 0x8D8E ("RGBA8I"),
        Rgb10A2ui = 0x906F ("RGB10_A2UI"),
        Rgba16ui = 0x8D76 ("RGBA16UI"),
        Rgba16i = 0x8D88 ("RGBA16I"),
        Rgba32i = 0x8D82 ("RGBA32I"),
        Rgba32ui = 0x8D70 ("RGBA32UI"),
        DepthComponent16 = 0x81A5 ("DEPTH_COMPONENT16"),
        DepthComponent24 = 0x81A6 ("DEPTH_COMPONENT24"),
        DepthComponent32f = 0x8CAC ("DEPTH_COMPONENT32F"),
        Depth24Stencil8 = 0x88F0 ("DEPTH24_STENCIL8"),
        Depth32fStencil8 = 0x8CAD ("DEPTH32F_STENCIL8"),
        R16 = 0x822A ("R16_EXT"),
        Rg16 = 0x822C ("RG16_EXT"),
        Rgb16 = 0x8054 ("RGB16_EXT"),
        Rgba16 = 0x805B ("RGBA16_EXT"),
        R16Snorm = 0x8F98 ("R16_SNORM_EXT"),
        Rg16Snorm = 0x8F99 ("RG16_SNORM_EXT"),
        Rgb16Snorm = 0x8F9A ("RGB16_SNORM_EXT"),
        Rgba16Snorm = 0x8F9B ("RGBA16_SNORM_EXT"),
    }
);

impl SizedFormat {
    /// The extension that the format belongs to; `None` for a format of
    /// OpenGL ES 3.0.
    pub fn extension(self) -> Option<crate::Extension> {
        use SizedFormat as S;
        matches!(
            self,
            S::R16
                | S::Rg16
                | S::Rgb16
                | S::Rgba16
                | S::R16Snorm
                | S::Rg16Snorm
                | S::Rgb16Snorm
                | S::Rgba16Snorm
        )
        .then_some(crate::Extension::TextureNorm16)
    }

    /// The first format and type of OpenGL ES 3.0.6 Table 3.2 for the
    /// format: the GPU process fills new images with zeros of this pair
    /// (WebGL 2 §3.7.6: `texStorage*` images are zero).
    pub fn upload_pair(self) -> (PixelFormat, PixelType) {
        use PixelFormat as F;
        use PixelType as T;
        use SizedFormat as S;
        match self {
            S::R8 => (F::Red, T::UnsignedByte),
            S::R8Snorm => (F::Red, T::Byte),
            S::R16f | S::R32f => (F::Red, T::Float),
            S::Rg8 => (F::Rg, T::UnsignedByte),
            S::Rg8Snorm => (F::Rg, T::Byte),
            S::Rg16f | S::Rg32f => (F::Rg, T::Float),
            S::R8ui => (F::RedInteger, T::UnsignedByte),
            S::R16ui => (F::RedInteger, T::UnsignedShort),
            S::R32ui => (F::RedInteger, T::UnsignedInt),
            S::R8i => (F::RedInteger, T::Byte),
            S::R16i => (F::RedInteger, T::Short),
            S::R32i => (F::RedInteger, T::Int),
            S::Rg8ui => (F::RgInteger, T::UnsignedByte),
            S::Rg16ui => (F::RgInteger, T::UnsignedShort),
            S::Rg32ui => (F::RgInteger, T::UnsignedInt),
            S::Rg8i => (F::RgInteger, T::Byte),
            S::Rg16i => (F::RgInteger, T::Short),
            S::Rg32i => (F::RgInteger, T::Int),
            S::Rgb8ui => (F::RgbInteger, T::UnsignedByte),
            S::Rgb16ui => (F::RgbInteger, T::UnsignedShort),
            S::Rgb32ui => (F::RgbInteger, T::UnsignedInt),
            S::Rgb8i => (F::RgbInteger, T::Byte),
            S::Rgb16i => (F::RgbInteger, T::Short),
            S::Rgb32i => (F::RgbInteger, T::Int),
            S::Rgba8ui => (F::RgbaInteger, T::UnsignedByte),
            S::Rgba16ui => (F::RgbaInteger, T::UnsignedShort),
            S::Rgba32ui => (F::RgbaInteger, T::UnsignedInt),
            S::Rgba8i => (F::RgbaInteger, T::Byte),
            S::Rgba16i => (F::RgbaInteger, T::Short),
            S::Rgba32i => (F::RgbaInteger, T::Int),
            S::Rgb10A2ui => (F::RgbaInteger, T::UnsignedInt2101010Rev),
            S::DepthComponent16 => (F::DepthComponent, T::UnsignedShort),
            S::DepthComponent24 => (F::DepthComponent, T::UnsignedInt),
            S::DepthComponent32f => (F::DepthComponent, T::Float),
            S::Depth24Stencil8 => (F::DepthStencil, T::UnsignedInt248),
            S::Depth32fStencil8 => (F::DepthStencil, T::Float32UnsignedInt248Rev),
            S::Rgb8 | S::Srgb8 | S::Rgb565 => (F::Rgb, T::UnsignedByte),
            S::Rgb8Snorm => (F::Rgb, T::Byte),
            S::R11fG11fB10f | S::Rgb9E5 | S::Rgb16f | S::Rgb32f => (F::Rgb, T::Float),
            S::Rgba8 | S::Srgb8Alpha8 | S::Rgb5A1 | S::Rgba4 => (F::Rgba, T::UnsignedByte),
            S::Rgba8Snorm => (F::Rgba, T::Byte),
            S::Rgb10A2 => (F::Rgba, T::UnsignedInt2101010Rev),
            S::Rgba16f | S::Rgba32f => (F::Rgba, T::Float),
            S::R16 => (F::Red, T::UnsignedShort),
            S::Rg16 => (F::Rg, T::UnsignedShort),
            S::Rgb16 => (F::Rgb, T::UnsignedShort),
            S::Rgba16 => (F::Rgba, T::UnsignedShort),
            S::R16Snorm => (F::Red, T::Short),
            S::Rg16Snorm => (F::Rg, T::Short),
            S::Rgb16Snorm => (F::Rgb, T::Short),
            S::Rgba16Snorm => (F::Rgba, T::Short),
        }
    }
}

protocol_enum!(
    /// The `format` of pixel transfers (OpenGL ES 3.0.6 Table 3.5).
    PixelFormat {
        DepthComponent = 0x1902 ("DEPTH_COMPONENT"),
        Red = 0x1903 ("RED"),
        Alpha = 0x1906 ("ALPHA"),
        Rgb = 0x1907 ("RGB"),
        Rgba = 0x1908 ("RGBA"),
        Luminance = 0x1909 ("LUMINANCE"),
        LuminanceAlpha = 0x190A ("LUMINANCE_ALPHA"),
        Rg = 0x8227 ("RG"),
        RgInteger = 0x8228 ("RG_INTEGER"),
        DepthStencil = 0x84F9 ("DEPTH_STENCIL"),
        RedInteger = 0x8D94 ("RED_INTEGER"),
        RgbInteger = 0x8D98 ("RGB_INTEGER"),
        RgbaInteger = 0x8D99 ("RGBA_INTEGER"),
    }
);

protocol_enum!(
    /// The `type` of pixel transfers (OpenGL ES 3.0.6 Table 3.4).
    PixelType {
        Byte = 0x1400 ("BYTE"),
        UnsignedByte = 0x1401 ("UNSIGNED_BYTE"),
        Short = 0x1402 ("SHORT"),
        UnsignedShort = 0x1403 ("UNSIGNED_SHORT"),
        Int = 0x1404 ("INT"),
        UnsignedInt = 0x1405 ("UNSIGNED_INT"),
        Float = 0x1406 ("FLOAT"),
        HalfFloat = 0x140B ("HALF_FLOAT"),
        UnsignedShort4444 = 0x8033 ("UNSIGNED_SHORT_4_4_4_4"),
        UnsignedShort5551 = 0x8034 ("UNSIGNED_SHORT_5_5_5_1"),
        UnsignedShort565 = 0x8363 ("UNSIGNED_SHORT_5_6_5"),
        UnsignedInt2101010Rev = 0x8368 ("UNSIGNED_INT_2_10_10_10_REV"),
        UnsignedInt248 = 0x84FA ("UNSIGNED_INT_24_8"),
        UnsignedInt10f11f11fRev = 0x8C3B ("UNSIGNED_INT_10F_11F_11F_REV"),
        UnsignedInt5999Rev = 0x8C3E ("UNSIGNED_INT_5_9_9_9_REV"),
        Float32UnsignedInt248Rev = 0x8DAD ("FLOAT_32_UNSIGNED_INT_24_8_REV"),
    }
);

protocol_enum!(
    /// The targets of `bindFramebuffer` and `framebufferTexture2D`.
    FramebufferTarget {
        ReadFramebuffer = 0x8CA8 ("READ_FRAMEBUFFER"),
        DrawFramebuffer = 0x8CA9 ("DRAW_FRAMEBUFFER"),
        Framebuffer = 0x8D40 ("FRAMEBUFFER"),
    }
);

protocol_enum!(
    /// The attachments of `framebufferTexture2D`: the color attachments up
    /// to swb's `MAX_COLOR_ATTACHMENTS` (6, ADR 0060 section 6), depth,
    /// stencil and both.
    Attachment {
        Color0 = 0x8CE0 ("COLOR_ATTACHMENT0"),
        Color1 = 0x8CE1 ("COLOR_ATTACHMENT1"),
        Color2 = 0x8CE2 ("COLOR_ATTACHMENT2"),
        Color3 = 0x8CE3 ("COLOR_ATTACHMENT3"),
        Color4 = 0x8CE4 ("COLOR_ATTACHMENT4"),
        Color5 = 0x8CE5 ("COLOR_ATTACHMENT5"),
        Depth = 0x8D00 ("DEPTH_ATTACHMENT"),
        Stencil = 0x8D20 ("STENCIL_ATTACHMENT"),
        DepthStencil = 0x821A ("DEPTH_STENCIL_ATTACHMENT"),
    }
);

protocol_enum!(
    /// The buffers of `drawBuffers` and `readBuffer`: `NONE`, `BACK` (the
    /// drawing buffer) and the color attachments up to 6.
    ColorBuffer {
        None = 0 ("NONE"),
        Back = 0x0405 ("BACK"),
        Color0 = 0x8CE0 ("COLOR_ATTACHMENT0"),
        Color1 = 0x8CE1 ("COLOR_ATTACHMENT1"),
        Color2 = 0x8CE2 ("COLOR_ATTACHMENT2"),
        Color3 = 0x8CE3 ("COLOR_ATTACHMENT3"),
        Color4 = 0x8CE4 ("COLOR_ATTACHMENT4"),
        Color5 = 0x8CE5 ("COLOR_ATTACHMENT5"),
    }
);

protocol_enum!(
    /// The internal formats of `renderbufferStorage*` (M23 step 5b3): the
    /// color-renderable sized formats of OpenGL ES 3.0.6 Table 3.13 and the
    /// depth and stencil formats of Table 3.14 with `STENCIL_INDEX8`
    /// (without `EXT_color_buffer_float`, which swb does not offer, no
    /// floating-point format is color-renderable). The browser records
    /// WebGL's `DEPTH_STENCIL` as `DEPTH24_STENCIL8` (WebGL 1 §6.6).
    RenderbufferFormat {
        R8 = 0x8229 ("R8"),
        Rg8 = 0x822B ("RG8"),
        Rgb8 = 0x8051 ("RGB8"),
        Rgb565 = 0x8D62 ("RGB565"),
        Rgba4 = 0x8056 ("RGBA4"),
        Rgb5A1 = 0x8057 ("RGB5_A1"),
        Rgba8 = 0x8058 ("RGBA8"),
        Rgb10A2 = 0x8059 ("RGB10_A2"),
        Rgb10A2ui = 0x906F ("RGB10_A2UI"),
        Srgb8Alpha8 = 0x8C43 ("SRGB8_ALPHA8"),
        R8i = 0x8231 ("R8I"),
        R8ui = 0x8232 ("R8UI"),
        R16i = 0x8233 ("R16I"),
        R16ui = 0x8234 ("R16UI"),
        R32i = 0x8235 ("R32I"),
        R32ui = 0x8236 ("R32UI"),
        Rg8i = 0x8237 ("RG8I"),
        Rg8ui = 0x8238 ("RG8UI"),
        Rg16i = 0x8239 ("RG16I"),
        Rg16ui = 0x823A ("RG16UI"),
        Rg32i = 0x823B ("RG32I"),
        Rg32ui = 0x823C ("RG32UI"),
        Rgba8i = 0x8D8E ("RGBA8I"),
        Rgba8ui = 0x8D7C ("RGBA8UI"),
        Rgba16i = 0x8D88 ("RGBA16I"),
        Rgba16ui = 0x8D76 ("RGBA16UI"),
        Rgba32i = 0x8D82 ("RGBA32I"),
        Rgba32ui = 0x8D70 ("RGBA32UI"),
        DepthComponent16 = 0x81A5 ("DEPTH_COMPONENT16"),
        DepthComponent24 = 0x81A6 ("DEPTH_COMPONENT24"),
        DepthComponent32f = 0x8CAC ("DEPTH_COMPONENT32F"),
        Depth24Stencil8 = 0x88F0 ("DEPTH24_STENCIL8"),
        Depth32fStencil8 = 0x8CAD ("DEPTH32F_STENCIL8"),
        StencilIndex8 = 0x8D48 ("STENCIL_INDEX8"),
        R16f = 0x822D ("R16F"),
        Rg16f = 0x822F ("RG16F"),
        Rgba16f = 0x881A ("RGBA16F"),
        R32f = 0x822E ("R32F"),
        Rg32f = 0x8230 ("RG32F"),
        Rgba32f = 0x8814 ("RGBA32F"),
        R11fG11fB10f = 0x8C3A ("R11F_G11F_B10F"),
        R16 = 0x822A ("R16_EXT"),
        Rg16 = 0x822C ("RG16_EXT"),
        Rgba16 = 0x805B ("RGBA16_EXT"),
    }
);

impl RenderbufferFormat {
    /// The extensions of which one makes the format a renderbuffer format
    /// (ADR 0181: the half float formats with either float extension);
    /// empty for a format of OpenGL ES 3.0.
    pub fn extensions(self) -> &'static [crate::Extension] {
        use crate::Extension as E;
        use RenderbufferFormat as F;
        match self {
            F::R16f | F::Rg16f | F::Rgba16f => &[E::ColorBufferFloat, E::ColorBufferHalfFloat],
            F::R32f | F::Rg32f | F::Rgba32f | F::R11fG11fB10f => &[E::ColorBufferFloat],
            F::R16 | F::Rg16 | F::Rgba16 => &[E::TextureNorm16],
            _ => &[],
        }
    }

    /// The value class of a color format: `Some(true)` for an unsigned
    /// integer format, `Some(false)` for a signed one, `None` for the
    /// others (which a new image clears with `glClear`).
    pub fn integer(self) -> Option<bool> {
        use RenderbufferFormat as F;
        match self {
            F::Rgb10A2ui
            | F::R8ui
            | F::R16ui
            | F::R32ui
            | F::Rg8ui
            | F::Rg16ui
            | F::Rg32ui
            | F::Rgba8ui
            | F::Rgba16ui
            | F::Rgba32ui => Some(true),
            F::R8i
            | F::R16i
            | F::R32i
            | F::Rg8i
            | F::Rg16i
            | F::Rg32i
            | F::Rgba8i
            | F::Rgba16i
            | F::Rgba32i => Some(false),
            _ => None,
        }
    }

    /// True for the formats with depth.
    pub fn has_depth(self) -> bool {
        use RenderbufferFormat as F;
        matches!(
            self,
            F::DepthComponent16
                | F::DepthComponent24
                | F::DepthComponent32f
                | F::Depth24Stencil8
                | F::Depth32fStencil8
        )
    }

    /// True for the formats with stencil.
    pub fn has_stencil(self) -> bool {
        use RenderbufferFormat as F;
        matches!(
            self,
            F::Depth24Stencil8 | F::Depth32fStencil8 | F::StencilIndex8
        )
    }
}

protocol_enum!(
    /// The targets of `beginQuery` and `endQuery` (OpenGL ES 3.0.6 §2.14,
    /// §4.1.6).
    QueryTarget {
        AnySamplesPassed = 0x8C2F ("ANY_SAMPLES_PASSED"),
        AnySamplesPassedConservative = 0x8D6A ("ANY_SAMPLES_PASSED_CONSERVATIVE"),
        TransformFeedbackPrimitivesWritten = 0x8C88 ("TRANSFORM_FEEDBACK_PRIMITIVES_WRITTEN"),
    }
);

impl QueryTarget {
    /// The slot of the target's active query: the two occlusion targets
    /// share one (OpenGL ES 3.0.6 §2.14: one occlusion query at a time).
    pub fn slot(self) -> usize {
        match self {
            QueryTarget::AnySamplesPassed | QueryTarget::AnySamplesPassedConservative => 0,
            QueryTarget::TransformFeedbackPrimitivesWritten => 1,
        }
    }
}

protocol_enum!(
    /// The primitive mode of `beginTransformFeedback` (OpenGL ES 3.0.6
    /// §2.15.2).
    FeedbackMode {
        Points = 0x0000 ("POINTS"),
        Lines = 0x0001 ("LINES"),
        Triangles = 0x0004 ("TRIANGLES"),
    }
);

impl FeedbackMode {
    /// The vertices of one primitive.
    pub fn vertices(self) -> u64 {
        match self {
            FeedbackMode::Points => 1,
            FeedbackMode::Lines => 2,
            FeedbackMode::Triangles => 3,
        }
    }

    /// The vertices that a draw of `count` vertices and `instances`
    /// instances captures: whole primitives only (OpenGL ES 3.0.6
    /// §2.15.2).
    pub fn captured(self, count: u32, instances: u32) -> u64 {
        let per = self.vertices();
        (u64::from(count) / per * per).saturating_mul(u64::from(instances))
    }
}

protocol_enum!(
    /// The error codes that the GPU process reports (`Errors`; OpenGL ES
    /// 3.0.6 §2.5).
    ErrorCode {
        InvalidEnum = 0x0500 ("INVALID_ENUM"),
        InvalidValue = 0x0501 ("INVALID_VALUE"),
        InvalidOperation = 0x0502 ("INVALID_OPERATION"),
        OutOfMemory = 0x0505 ("OUT_OF_MEMORY"),
        InvalidFramebufferOperation = 0x0506 ("INVALID_FRAMEBUFFER_OPERATION"),
    }
);

/// The bits of `clear` (OpenGL ES 3.0.6 §4.2.3).
pub const CLEAR_BITS: u32 = 0x0100 | 0x0400 | 0x4000;

#[cfg(test)]
mod tests {
    use super::{Attachment, AttribType, BufferTarget, PixelType, SizedFormat, TextureParameter};

    #[test]
    fn values_round_trip() {
        for format in SizedFormat::ALL {
            assert_eq!(SizedFormat::from_gl(format.gl()), Some(*format));
        }
        for kind in PixelType::ALL {
            assert_eq!(PixelType::from_gl(kind.gl()), Some(*kind));
        }
        // The 54 formats of OpenGL ES 3.0 and the 8 of `EXT_texture_norm16`.
        assert_eq!(SizedFormat::ALL.len(), 62);
        let core = SizedFormat::ALL.iter().filter(|f| f.extension().is_none());
        assert_eq!(core.count(), 54);
        assert!(TextureParameter::MaxAnisotropy.allows_float(1.0));
        assert!(!TextureParameter::MaxAnisotropy.allows_float(0.5));
        assert!(!TextureParameter::MaxAnisotropy.allows_float(f32::NAN));
        assert!(!TextureParameter::MaxAnisotropy.allows(4));
        assert!(TextureParameter::MinLod.allows_float(-3.5));
        assert!(!TextureParameter::WrapS.allows_float(1.0));
        assert_eq!(super::RenderbufferFormat::Rgba8.extensions(), []);
        assert_eq!(super::RenderbufferFormat::R32f.extensions().len(), 1);
        assert_eq!(BufferTarget::from_gl(0x88EB), Some(BufferTarget::PixelPack));
        assert_eq!(
            BufferTarget::from_gl(0x88EC),
            Some(BufferTarget::PixelUnpack)
        );
        assert_eq!(BufferTarget::from_gl(0x8A11), Some(BufferTarget::Uniform));
        assert_eq!(
            BufferTarget::from_gl(0x8C8E),
            Some(BufferTarget::TransformFeedback)
        );
        assert_eq!(BufferTarget::from_gl(0x8F3F), None, "DRAW_INDIRECT_BUFFER");
        assert!(AttribType::Int.is_integer() && !AttribType::Float.is_integer());
        assert!(!AttribType::Int2101010Rev.is_integer());
        assert_eq!(Attachment::from_gl(0x8CE6), None, "COLOR_ATTACHMENT6");
    }

    #[test]
    fn texture_parameter_values() {
        assert!(TextureParameter::MinFilter.allows(0x2703));
        assert!(!TextureParameter::MagFilter.allows(0x2703));
        assert!(TextureParameter::WrapR.allows(0x812F));
        assert!(
            !TextureParameter::WrapS.allows(0x2900),
            "CLAMP of desktop GL"
        );
        assert!(!TextureParameter::BaseLevel.allows(-1));
        assert!(TextureParameter::MinLod.allows(-1000));
        assert!(TextureParameter::CompareFunc.allows(0x0203));
        assert!(!TextureParameter::CompareFunc.allows(0x0208));
        assert!(!TextureParameter::CompareMode.allows(1));
    }
}
