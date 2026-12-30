//! Нейросети через ONNX Runtime: на видеокарте (DirectML — NVIDIA, AMD, Intel),
//! при неудаче — на процессоре.

use anyhow::{anyhow, Result};
use ndarray::{Array2, Array3, Array4, Ix2, Ix3, Ix4};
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
}

pub const SPECS: [Spec; 3] = [
    Spec {
        file: "lama.onnx",
        title: "LaMa для манги",
        url: "https://huggingface.co/ogkalu/lama-manga-onnx-dynamic/resolve/main/lama-manga-dynamic.onnx",
        size: 206_291_843,
        sha256: "de31ffa5ba26916b8ea35319f6c12151ff9654d4261bccf0583a69bb095315f9",
        source: "AnimeMangaInpainting (dreMaz), MIT; ONNX — ogkalu, Apache-2.0",
    },
    Spec {
        file: "detector.onnx",
        title: "Поиск баблов",
        url: "https://huggingface.co/ogkalu/comic-text-and-bubble-detector/resolve/main/detector.onnx",
        size: 168_481_531,
        sha256: "065744e91c0594ad8663aa8b870ce3fb27222942eded5a3cc388ce23421bd195",
        source: "comic-text-and-bubble-detector (ogkalu), Apache-2.0",
    },
    Spec {
        file: "letters.onnx",
        title: "Контуры букв",
        url: "https://huggingface.co/mayocream/comic-text-detector-onnx/resolve/main/comic-text-detector.onnx",
        size: 94_669_756,
        sha256: "1a86ace74961413cbd650002e7bb4dcec4980ffa21b2f19b86933372071d718f",
        source: "comic-text-detector (dmMaze), GPL-3.0",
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
