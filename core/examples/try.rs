//! Прогон движка по файлам без окна: cargo run --release --example try -- папка_вывода файлы…
use chistovik::{clean, mask::Mask, models::Net, vision::*};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (out, files) = args.split_first().expect("папка и файлы");
    let (mut det, mut let_, mut lama) = (Net::load("detector.onnx", true)?, Net::load("letters.onnx", true)?, Net::load("lama.onnx", true)?);
    for f in files {
        let img = chistovik::project::read_rgb(f.as_ref())?;
        let (w, h) = img.dimensions();
        let name = std::path::Path::new(f).file_stem().unwrap().to_string_lossy().to_string();
        let t = std::time::Instant::now();
        let found = find_boxes(&mut det, &img, 0.38)?;
        let map = letter_map(&mut let_, &img)?;
        let mut rs = regions(&img, &found, &map);
        sort_reading(&mut rs, true);
        let (mut res, mut hole) = (img.clone(), Mask::new(0, 0, w as usize, h as usize));
        for r in &rs {
            let m = clean::wipe_mask(&img, &map, r, &rs, 0);
            if r.flat { clean::fill(&mut res, &m, r.fill) } else { hole.or(&m) }
        }
        if !hole.is_empty() { clean::inpaint(&mut lama, &mut res, &hole)?; }
        println!("{name}: мест {}, {:?}", rs.len(), t.elapsed());
        let mut v = image::RgbImage::new(w * 2, h);
        image::imageops::replace(&mut v, &img, 0, 0);
        clean::fill(&mut v, &hole, [230, 40, 200]);
        image::imageops::replace(&mut v, &res, w as i64, 0);
        v.save(format!("{out}/{name}.png"))?;
    }
    Ok(())
}
