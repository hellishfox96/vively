use image::{
    codecs::ico::{IcoEncoder, IcoFrame},
    ExtendedColorType,
};
use std::{fs::File, path::PathBuf};
fn main() {
    slint_build::compile("ui/app.slint").expect("Vively UI");
    println!("cargo:rerun-if-changed=logo.svg");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut res = winresource::WindowsResource::new();
    res.set("FileDescription", "Vively")
        .set("ProductName", "Vively")
        .set("OriginalFilename", "Vively.exe")
        .set("InternalName", "Vively");
    let logo = std::fs::read_to_string("logo.svg").expect("Vively logo.svg");
    // ID 1 remains the application icon. IDs 101–104 correspond to taskbar::TASKS.
    for (id,path,color) in [
        ("1","",""),
        ("101","M5 7h14M5 17h14 M10 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0 M19 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0","#28ceb3"),
        ("102","M2.5 12Q12 -1 21.5 12Q12 25 2.5 12Z M15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0","#28ceb3"),
        ("103","M9 6a3 3 0 0 1 6 0v5a3 3 0 0 1-6 0Z M5 11a7 7 0 0 0 14 0 M12 18v3","#28ceb3"),
        ("104","M12 3.5v8 M7 6a8 8 0 1 0 10 0","#ec6a5e")
    ]{
        let svg=if id=="1" {logo.clone()} else {
            format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><rect width="24" height="24" rx="6" fill="#16191f"/><path d="{path}" fill="#16191f" stroke="{color}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/></svg>"##)
        };
        let tree=resvg::usvg::Tree::from_str(&svg,&Default::default()).expect("SVG icon");
        let mut frames=vec![];
        for n in [16u32,20,24,28,32,36,40,48,64,96,128,256] {
            let mut pix=resvg::tiny_skia::Pixmap::new(n,n).unwrap();
            // Tighten the transparent margins on small icons only. Render the
            // vector at the target size to preserve detail in the taskbar.
            let side=tree.size().width().max(tree.size().height());
            let bounds=tree.root().abs_stroke_bounding_box();
            let zoom=if id=="1" && n<=64 {(0.90*side/bounds.width().max(bounds.height())).max(1.)}else{1.};
            let k=n as f32/side*zoom;
            let shift=n as f32*(1.-zoom)/2.;
            resvg::render(&tree,resvg::tiny_skia::Transform::from_row(k,0.,0.,k,shift,shift),&mut pix.as_mut());
            let rgba:Vec<u8>=pix.pixels().iter().flat_map(|p|{let c=p.demultiply();[c.red(),c.green(),c.blue(),c.alpha()]}).collect();
            if id=="1" && n==64 {
                image::save_buffer(out.join("vively.png"),&rgba,n,n,image::ColorType::Rgba8).unwrap();
                // Supersampled source for the DPI-specific Settings image.
                let mut large=resvg::tiny_skia::Pixmap::new(4*n,4*n).unwrap();
                resvg::render(&tree,resvg::tiny_skia::Transform::from_row(k*4.,0.,0.,k*4.,shift*4.,shift*4.),&mut large.as_mut());
                large.save_png(out.join("settings-logo.png")).unwrap();
            }
            frames.push(IcoFrame::as_png(&rgba,n,n,ExtendedColorType::Rgba8).unwrap());
        }
        let file=out.join(format!("{id}.ico"));
        IcoEncoder::new(File::create(&file).unwrap()).encode_images(&frames).unwrap();
        // Avoid winresource escaping the apostrophe in the project directory.
        res.append_rc_content(&format!(r#"{id} ICON "{}""#,file.to_string_lossy().replace('\\',"/")));
    }
    {
        // Layered child windows require a Windows 8+ compatibility declaration.
        res.set_manifest(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
<supportedOS Id="{4a2f28e3-53b9-4441-ba9c-d69d4a4a6e38}"/>
<supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
</application></compatibility></assembly>"#,
        );
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        res.compile().expect("Windows icons");
    }
}
