use crate::model::{Settings, CORNERS};
use image::RgbaImage;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Area {
    pub fn place(self, s: &Settings, image: &RgbaImage, offset: (i32, i32)) -> (Area, bool) {
        self.place_scaled(s, image, offset, 100)
    }
    pub fn place_scaled(
        self,
        s: &Settings,
        image: &RgbaImage,
        offset: (i32, i32),
        percent: i32,
    ) -> (Area, bool) {
        let free = s.anchor == "Free";
        let margin = if free {
            0
        } else {
            s.margin.min((self.w.min(self.h) - 1) / 2)
        };
        let (iw, ih) = (image.width() as f64, image.height() as f64);
        let scale = (s.size as f64 * percent as f64 / 100. / iw.max(ih))
            .min((self.w - 2 * margin) as f64 / iw)
            .min((self.h - 2 * margin) as f64 / ih);
        let (w, h) = (
            (iw * scale).round().max(1.) as i32,
            (ih * scale).round().max(1.) as i32,
        );
        let (dx, dy) = (self.w - w, self.h - h);
        let corner = CORNERS.iter().position(|v| *v == s.corner).unwrap_or(3);
        let (x, y) = if free {
            (
                (s.free_x * dx as f64).round() as i32,
                (s.free_y * dy as f64).round() as i32,
            )
        } else {
            (
                if corner % 2 == 0 { margin } else { dx - margin },
                if corner < 2 { margin } else { dy - margin },
            )
        };
        let mirror = s.mirror_on_left && if free { 2 * x < dx } else { corner % 2 == 0 };
        (
            Area {
                x: self.x + (x.saturating_add(offset.0)).clamp(0, dx),
                y: self.y + (y.saturating_add(offset.1)).clamp(0, dy),
                w,
                h,
            },
            mirror,
        )
    }
}
fn monitor_at(drop: Area, screens: &[(String, Area)]) -> Option<&(String, Area)> {
    screens.iter().max_by_key(|(_, a)| {
        ((a.x + a.w).min(drop.x + drop.w) - a.x.max(drop.x)).max(0)
            * ((a.y + a.h).min(drop.y + drop.h) - a.y.max(drop.y)).max(0)
    })
}
pub fn drag_mirror(drop: Area, screens: &[(String, Area)]) -> bool {
    monitor_at(drop, screens).is_some_and(|(_, a)| 2 * (drop.x - a.x) + drop.w < a.w)
}
pub fn record(s: &mut Settings, drop: Area, screens: &[(String, Area)], image: &RgbaImage) {
    let Some((name, area)) = monitor_at(drop, screens) else {
        return;
    };
    s.anchor = "Free".into();
    s.free_monitor = name.clone();
    let size = area.place(s, image, (0, 0)).0;
    s.free_x = ((drop.x - area.x) as f64 / (area.w - size.w).max(1) as f64).clamp(0., 1.);
    s.free_y = ((drop.y - area.y) as f64 / (area.h - size.h).max(1) as f64).clamp(0., 1.);
}
