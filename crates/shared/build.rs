use std::{env, fs, io::Cursor, path::PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let brand = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?).join("../../assets/brand");
    let source = brand.join("lumen_mark.svg");
    println!("cargo:rerun-if-changed={}", source.display());

    let mark = fs::read_to_string(&source)?;
    let start = mark.find('>').ok_or("Missing SVG root")? + 1;
    let end = mark.rfind("</svg>").ok_or("Missing SVG end tag")?;
    let paths = mark[start..end].trim();

    let badge = r##"<rect x="0.6" y="0.6" width="22.8" height="22.8" rx="5.2" fill="#0B0F19" stroke="#384866" stroke-width="0.7"/>
<rect x="1.3" y="1.3" width="21.4" height="21.4" rx="4.5" fill="none" stroke="#1E293B" stroke-width="0.5"/>"##;

    let app_svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">{badge}<g>{paths}</g></svg>"#
    );
    let tray_svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><g>{paths}</g></svg>"#
    );

    let app_tree = resvg::usvg::Tree::from_str(&app_svg, &resvg::usvg::Options::default())?;
    let tray_tree = resvg::usvg::Tree::from_str(&tray_svg, &resvg::usvg::Options::default())?;

    let render = |tree: &resvg::usvg::Tree, size: u32| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).ok_or("Invalid icon size")?;
        let scale = size as f32 / 24.0;
        resvg::render(
            tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        Ok(pixmap.encode_png()?)
    };

    write_if_changed(brand.join("lumenwall_logo_512.png"), &render(&app_tree, 512)?)?;
    write_if_changed(brand.join("lumenwall_tray.png"), &render(&tray_tree, 32)?)?;

    let mut directory = ico::IconDir::new(ico::ResourceType::Icon);
    for size in [16, 24, 32, 48, 64, 256] {
        let image = ico::IconImage::read_png(Cursor::new(render(&app_tree, size)?))?;
        directory.add_entry(ico::IconDirEntry::encode(&image)?);
    }
    let mut icon = Vec::new();
    directory.write(&mut icon)?;
    write_if_changed(brand.join("lumenwall_app.ico"), &icon)?;
    Ok(())
}

fn write_if_changed(path: PathBuf, bytes: &[u8]) -> std::io::Result<()> {
    if fs::read(&path).ok().as_deref() != Some(bytes) {
        fs::write(path, bytes)?;
    }
    Ok(())
}
