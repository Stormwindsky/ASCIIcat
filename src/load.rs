use resvg::{tiny_skia::{Pixmap, Transform}, usvg};
use serde_json::Value;
use std::{collections::HashMap, io::Read};

pub struct Costume { pub name: String, pub pix: Pixmap, pub cx: f32, pub cy: f32, pub res: f32 }
pub struct Proc { pub ids: Vec<String>, pub names: Vec<String>, pub warp: bool, pub body: Option<String> }
pub struct Target { pub name: String, pub blocks: Value, pub costumes: Vec<Costume>, pub procs: HashMap<String, Proc> }

fn raster(data: &[u8], svg: bool) -> Option<Pixmap> {
    if !svg { return Pixmap::decode_png(data).ok(); }
    let tree = usvg::Tree::from_data(data, &usvg::Options::default()).ok()?;
    let s = tree.size();
    let mut p = Pixmap::new((s.width().ceil() as u32).clamp(1, 2048), (s.height().ceil() as u32).clamp(1, 2048))?;
    resvg::render(&tree, Transform::identity(), &mut p.as_mut());
    Some(p)
}

fn strings(v: &Value) -> Vec<String> {
    serde_json::from_str(v.as_str().unwrap_or("[]")).unwrap_or_default()
}

pub fn load(path: &str) -> Result<(Value, Vec<Target>), Box<dyn std::error::Error>> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut json = String::new();
    zip.by_name("project.json")?.read_to_string(&mut json)?;
    let data: Value = serde_json::from_str(&json)?;
    let mut targets = Vec::new();
    for t in data["targets"].as_array().ok_or("no targets")? {
        let mut costumes = Vec::new();
        for c in t["costumes"].as_array().into_iter().flatten() {
            let file = c["md5ext"].as_str().unwrap_or("");
            let mut bytes = Vec::new();
            if let Ok(mut f) = zip.by_name(file) { f.read_to_end(&mut bytes)?; }
            let pix = raster(&bytes, file.ends_with(".svg")).unwrap_or_else(|| Pixmap::new(1, 1).unwrap());
            costumes.push(Costume {
                name: c["name"].as_str().unwrap_or("").into(), pix,
                cx: c["rotationCenterX"].as_f64().unwrap_or(0.0) as f32,
                cy: c["rotationCenterY"].as_f64().unwrap_or(0.0) as f32,
                res: c["bitmapResolution"].as_f64().unwrap_or(1.0) as f32,
            });
        }
        let blocks = t["blocks"].clone();
        let mut procs = HashMap::new();
        for b in blocks.as_object().into_iter().flat_map(|m| m.values()) {
            if b["opcode"] != "procedures_definition" { continue; }
            let m = &blocks[b["inputs"]["custom_block"][1].as_str().unwrap_or("")]["mutation"];
            procs.insert(m["proccode"].as_str().unwrap_or("").to_string(), Proc {
                ids: strings(&m["argumentids"]), names: strings(&m["argumentnames"]),
                warp: m["warp"] == "true" || m["warp"] == true,
                body: b["next"].as_str().map(String::from),
            });
        }
        targets.push(Target { name: t["name"].as_str().unwrap_or("").into(), blocks, costumes, procs });
    }
    Ok((data, targets))
}
