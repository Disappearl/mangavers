//! Нейросети через ONNX Runtime: на видеокарте (DirectML — NVIDIA, AMD, Intel),
//! при неудаче — на процессоре.

use anyhow::{anyhow, Result};
use ndarray::{Array2, Array3, Array4, ArrayD, Ix2, Ix3, Ix4};
use ort::{
    environment::Environment,
    ep,
    session::{builder::GraphOptimizationLevel, Session},
    value::Tensor,
};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Модель на диске и откуда её взять, если её нет.
pub struct Spec {
    pub file: &'static str,
    pub title: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    pub source: &'static str,
    /// Нужна только для раскладки по смыслу: качается, когда человек её включит.
    pub extra: bool,
}

pub const SPECS: [Spec; 11] = [
    Spec {
        file: "lama.onnx",
        title: "LaMa для манги",
        url: "https://huggingface.co/ogkalu/lama-manga-onnx-dynamic/resolve/main/lama-manga-dynamic.onnx",
        size: 206_291_843,
        sha256: "de31ffa5ba26916b8ea35319f6c12151ff9654d4261bccf0583a69bb095315f9",
        source: "AnimeMangaInpainting (dreMaz), MIT; ONNX — ogkalu, Apache-2.0",
        extra: false,
    },
    Spec {
        file: "detector.onnx",
        title: "Поиск баблов",
        url: "https://huggingface.co/ogkalu/comic-text-and-bubble-detector/resolve/main/detector.onnx",
        size: 168_481_531,
        sha256: "065744e91c0594ad8663aa8b870ce3fb27222942eded5a3cc388ce23421bd195",
        source: "comic-text-and-bubble-detector (ogkalu), Apache-2.0",
        extra: false,
    },
    Spec {
        file: "letters.onnx",
        title: "Контуры букв",
        url: "https://huggingface.co/mayocream/comic-text-detector-onnx/resolve/main/comic-text-detector.onnx",
        size: 94_669_756,
        sha256: "1a86ace74961413cbd650002e7bb4dcec4980ffa21b2f19b86933372071d718f",
        source: "comic-text-detector (dmMaze), GPL-3.0",
        extra: false,
    },
    Spec {
        file: "read-eyes.onnx",
        title: "Чтение баблов",
        url: "https://huggingface.co/genshiai-daichi/baberu-ocr/resolve/b9868433dbda3ed9ba1357d008599ff4ada873d5/onnx/vision_int4.onnx",
        size: 52_293_486,
        sha256: "1967ecef502e4c1e1e7c512ea0a2e06396b39ded87a8a9cc77bd7db2e981a361",
        source: "Baberu OCR (genshiai-daichi), Apache-2.0",
        extra: true,
    },
    Spec {
        file: "read-first.onnx",
        title: "Чтение баблов",
        url: "https://huggingface.co/genshiai-daichi/baberu-ocr/resolve/b9868433dbda3ed9ba1357d008599ff4ada873d5/onnx/decoder_prefill_int8.onnx",
        size: 35_133_596,
        sha256: "187a59cb61d3870f1f97c9eb027eb34ff19d023fba801cda113a13870be0b724",
        source: "Baberu OCR (genshiai-daichi), Apache-2.0",
        extra: true,
    },
    Spec {
        file: "read-next.onnx",
        title: "Чтение баблов",
        url: "https://huggingface.co/genshiai-daichi/baberu-ocr/resolve/b9868433dbda3ed9ba1357d008599ff4ada873d5/onnx/decoder_step_int8.onnx",
        size: 34_715_466,
        sha256: "46640b0b3db77f0f0eef660bbe5dc9126a5e0fb49eb2786b2edba7b0371d9769",
        source: "Baberu OCR (genshiai-daichi), Apache-2.0",
        extra: true,
    },
    Spec {
        file: "read-chars.json",
        title: "Чтение баблов",
        url: "https://huggingface.co/genshiai-daichi/baberu-ocr/resolve/b9868433dbda3ed9ba1357d008599ff4ada873d5/tokenizer/vocab.json",
        size: 130_761,
        sha256: "681de4eb83154a397af49e2ddae4705041b12a22e16fe00860b829e889e5f47c",
        source: "Baberu OCR (genshiai-daichi), Apache-2.0",
        extra: true,
    },
    Spec {
        file: "read-korean.onnx",
        title: "Чтение корейского",
        url: "https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx/resolve/5c6f574b8e2230adf4287b33e736d71b9fabd28e/inference.onnx",
        size: 13_418_787,
        sha256: "92f0b7785e64fc9090106a241cf4c1eb97472824558272751b88a2a4476d3a08",
        source: "PP-OCRv5 (PaddlePaddle), Apache-2.0",
        extra: true,
    },
    Spec {
        file: "read-korean.yml",
        title: "Чтение корейского",
        url: "https://huggingface.co/PaddlePaddle/korean_PP-OCRv5_mobile_rec_onnx/resolve/5c6f574b8e2230adf4287b33e736d71b9fabd28e/inference.yml",
        size: 96_039,
        sha256: "f757fa1c40e99edcf27e9cce879b93eb2a51fa46f5ef39095689b8c37dd75998",
        source: "PP-OCRv5 (PaddlePaddle), Apache-2.0",
        extra: true,
    },
    Spec {
        file: "sense.onnx",
        title: "Сверка смысла",
        url: "https://huggingface.co/Xenova/LaBSE/resolve/147002d501fc76ecd313c631999ea796520fea74/onnx/model_quantized.onnx",
        size: 471_527_949,
        sha256: "2d209704455c8e5718dbef9c46ca22c823eb35256b74b4122d90845310c7ef82",
        source: "LaBSE (Google), Apache-2.0; ONNX — Xenova",
        extra: true,
    },
    Spec {
        file: "sense-words.txt",
        title: "Сверка смысла",
        url: "https://huggingface.co/Xenova/LaBSE/resolve/147002d501fc76ecd313c631999ea796520fea74/vocab.txt",
        size: 5_220_781,
        sha256: "7453247caa2cf23116c1da332bec0cc1c9ef896b7803591a62ad2007b7a33c33",
        source: "LaBSE (Google), Apache-2.0; ONNX — Xenova",
        extra: true,
    },
];

/// Папка рядом с программой; при разработке — в корне проекта.
pub fn near_exe(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors()
        .skip(1)
        .map(|d| d.join(name))
        .find(|p| p.is_dir())
        .unwrap_or_else(|| exe.parent().unwrap_or(Path::new(".")).join(name))
}

fn env() -> Result<&'static Environment> {
    static ENV: OnceLock<Environment> = OnceLock::new();
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock();
    if let Some(e) = ENV.get() {
        return Ok(e);
    }
    load_with_neighbours(&near_exe("runtime").join("onnxruntime.dll"));
    let e = ort::init_from(near_exe("runtime").join("onnxruntime.dll"))
        .map_err(|e| anyhow!("не открылась библиотека нейросетей: {e}"))?
        .with_name("chistovik")
        .with_telemetry(false)
        .build()?;
    Ok(ENV.get_or_init(|| e))
}

/// Вход сети: дробные числа или номера.
pub enum Feed {
    F(ArrayD<f32>),
    I(ArrayD<i64>),
}

pub struct Net {
    session: Session,
    pub gpu: bool,
}

impl Net {
    pub fn load(file: &str, gpu: bool) -> Result<Net> {
        let path = near_exe("models").join(file);
        if !path.is_file() {
            return Err(anyhow!("нет файла модели {file}"));
        }
        if gpu {
            match Self::open(&path, true) {
                Ok(n) => return Ok(n),
                Err(e) => eprintln!("{file}: видеокарта не взяла, считаю на процессоре: {e}"),
            }
        }
        Self::open(&path, false)
    }

    fn open(path: &Path, gpu: bool) -> Result<Net> {
        let err = |e: ort::Error<_>| anyhow!("{e}");
        let mut b = Session::builder(env()?)?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(err)?;
        if gpu {
            // DirectML работает только последовательно и без шаблонов памяти.
            b = b.with_memory_pattern(false).map_err(err)?;
            b = b.with_parallel_execution(false).map_err(err)?;
            let dml = ep::DirectML::default().with_performance_preference(ep::directml::PerformancePreference::HighPerformance);
            b = b.with_execution_providers([dml.build().error_on_failure()]).map_err(err)?;
        }
        Ok(Net { session: b.commit_from_file(path)?, gpu })
    }

    /// Любая сеть: именованные входы, все выходы дробными числами по порядку.
    pub fn run(&mut self, feed: Vec<(String, Feed)>) -> Result<Vec<ArrayD<f32>>> {
        let mut inputs: Vec<(String, ort::value::DynValue)> = Vec::with_capacity(feed.len());
        for (name, v) in feed {
            let v = match v {
                Feed::F(a) => Tensor::from_array(a)?.into_dyn(),
                Feed::I(a) => Tensor::from_array(a)?.into_dyn(),
            };
            inputs.push((name, v));
        }
        let out = self.session.run(inputs)?;
        (0..out.len()).map(|i| Ok(out[i].try_extract_array::<f32>()?.to_owned())).collect()
    }

    /// LaMa: картинка 0..1 и маска 0/1, стороны кратны 8.
    pub fn inpaint(&mut self, image: Array4<f32>, mask: Array4<f32>) -> Result<Array4<f32>> {
        let out = self.session.run(ort::inputs![
            "image" => Tensor::from_array(image)?,
            "mask" => Tensor::from_array(mask)?,
        ])?;
        Ok(out[0].try_extract_array::<f32>()?.into_dimensionality::<Ix4>()?.to_owned())
    }

    /// Детектор баблов: (метки, рамки, уверенность) в точках картинки `size` = (ширина, высота).
    pub fn boxes(&mut self, image: Array4<f32>, size: (u32, u32)) -> Result<(Array2<i64>, Array3<f32>, Array2<f32>)> {
        let size = Array2::from_shape_vec((1, 2), vec![size.0 as i64, size.1 as i64])?;
        let out = self.session.run(ort::inputs![
            "images" => Tensor::from_array(image)?,
            "orig_target_sizes" => Tensor::from_array(size)?,
        ])?;
        Ok((
            out["labels"].try_extract_array::<i64>()?.into_dimensionality::<Ix2>()?.to_owned(),
            out["boxes"].try_extract_array::<f32>()?.into_dimensionality::<Ix3>()?.to_owned(),
            out["scores"].try_extract_array::<f32>()?.into_dimensionality::<Ix2>()?.to_owned(),
        ))
    }

    /// Контуры букв на квадрате 1024×1024.
    pub fn letters(&mut self, image: Array4<f32>) -> Result<Array4<f32>> {
        let out = self.session.run(ort::inputs!["images" => Tensor::from_array(image)?])?;
        Ok(out["seg"].try_extract_array::<f32>()?.into_dimensionality::<Ix4>()?.to_owned())
    }
}

/// Загружает библиотеку вместе с соседями из её папки. Обычная загрузка ищет DirectML и части Visual C++ только в Windows,
/// а на чужом компьютере их там может не быть или они старые.
fn load_with_neighbours(path: &std::path::Path) {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut std::ffi::c_void, flags: u32) -> *mut std::ffi::c_void;
    }
    const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 8;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // Неудачу подробно объяснит сам ONNX Runtime при запуске.
    unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
}
