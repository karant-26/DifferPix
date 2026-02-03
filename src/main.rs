use eframe::egui;
use egui::{ColorImage, TextureHandle, TextureOptions, Vec2, Pos2, Rect, Sense};
use image::{DynamicImage, imageops};
use rfd::FileDialog;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::fs::File;
use std::io::BufReader;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([800.0, 600.0]),
        ..Default::default()
    };
    
    eframe::run_native(
        "DifferPix",
        options,
        Box::new(|cc| Ok(Box::new(DifferPixApp::new(cc)))),
    )
}

struct DifferPixApp {
    directories: Vec<PathBuf>,
    matching_images: Vec<(String, Vec<Option<PathBuf>>)>,
    current_index: usize,
    view_mode: ViewMode,
    blend_amount: f32,
    is_flipped: bool,
    compare_pair: (usize, usize),
    
    // Shared zoom/pan state
    zoom: f32,
    pan_offset: Vec2,
    
    // Image cache
    image_cache: HashMap<PathBuf, Arc<ColorImage>>,
    texture_cache: HashMap<PathBuf, TextureHandle>,
    
    // Preload queue
    preload_paths: Vec<PathBuf>,
}

#[derive(PartialEq, Clone, Copy)]
enum ViewMode {
    Multi,
    Compare,
}

impl DifferPixApp {
    fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        Self {
            directories: vec![],
            matching_images: vec![],
            current_index: 0,
            view_mode: ViewMode::Multi,
            blend_amount: 0.5,
            is_flipped: false,
            compare_pair: (0, 1),
            zoom: 1.0,
            pan_offset: Vec2::ZERO,
            image_cache: HashMap::new(),
            texture_cache: HashMap::new(),
            preload_paths: vec![],
        }
    }
    
    fn load_directory(&mut self, index: usize) {
        if let Some(folder) = FileDialog::new().pick_folder() {
            while self.directories.len() <= index {
                self.directories.push(PathBuf::new());
            }
            self.directories[index] = folder;
            self.scan_directories();
        }
    }
    
    fn scan_directories(&mut self) {
        let valid_dirs: Vec<_> = self.directories.iter()
            .filter(|d| d.exists())
            .cloned()
            .collect();
        
        if valid_dirs.len() < 2 {
            return;
        }
        
        let extensions = ["png", "jpg", "jpeg", "bmp", "tiff", "webp"];
        let mut files_by_base: HashMap<String, Vec<Option<PathBuf>>> = HashMap::new();
        
        for (dir_idx, dir) in valid_dirs.iter().enumerate() {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.filter_map(|e| e.ok()) {
                    let path = entry.path();
                    if !path.is_file() { continue; }
                    
                    let ext = path.extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_lowercase())
                        .unwrap_or_default();
                    
                    if !extensions.contains(&ext.as_str()) { continue; }
                    
                    let filename = path.file_stem()
                        .and_then(|n| n.to_str())
                        .unwrap_or("");
                    
                    if filename.starts_with('.') { continue; }
                    
                    // Use first 10 chars as key
                    let base_key: String = filename.chars().take(10).collect::<String>().to_lowercase();
                    
                    let entry = files_by_base.entry(base_key).or_insert_with(|| {
                        vec![None; valid_dirs.len()]
                    });
                    entry[dir_idx] = Some(path);
                }
            }
        }
        
        // Keep only images in at least 2 directories
        self.matching_images = files_by_base
            .into_iter()
            .filter(|(_, paths)| paths.iter().filter(|p| p.is_some()).count() >= 2)
            .map(|(key, paths)| {
                let name = paths.iter()
                    .find_map(|p| p.as_ref())
                    .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
                    .unwrap_or(key);
                (name, paths)
            })
            .collect();
        
        self.matching_images.sort_by(|a, b| a.0.cmp(&b.0));
        self.current_index = 0;
        self.preload_adjacent();
    }
    
    fn preload_adjacent(&mut self) {
        self.preload_paths.clear();
        
        for offset in -1..=2i32 {
            let idx = self.current_index as i32 + offset;
            if idx < 0 || idx >= self.matching_images.len() as i32 { continue; }
            
            for path in &self.matching_images[idx as usize].1 {
                if let Some(p) = path {
                    if !self.image_cache.contains_key(p) {
                        self.preload_paths.push(p.clone());
                    }
                }
            }
        }
    }
    
    fn load_image(&mut self, path: &PathBuf) -> Option<Arc<ColorImage>> {
        if let Some(cached) = self.image_cache.get(path) {
            return Some(cached.clone());
        }
        
        if let Ok(img) = image::open(path) {
            // Apply EXIF orientation
            let img = self.apply_exif_orientation(path, img);
            
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let pixels = rgba.into_raw();
            let color_image = ColorImage::from_rgba_unmultiplied(size, &pixels);
            let arc = Arc::new(color_image);
            self.image_cache.insert(path.clone(), arc.clone());
            return Some(arc);
        }
        None
    }
    
    /// Read EXIF orientation and apply rotation/flip
    fn apply_exif_orientation(&self, path: &PathBuf, img: DynamicImage) -> DynamicImage {
        let file = match File::open(path) {
            Ok(f) => f,
            Err(_) => return img,
        };
        
        let mut bufreader = BufReader::new(&file);
        let exif_reader = exif::Reader::new();
        let exif = match exif_reader.read_from_container(&mut bufreader) {
            Ok(e) => e,
            Err(_) => return img,
        };
        
        let orientation = exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
            .and_then(|f| f.value.get_uint(0))
            .unwrap_or(1);
        
        match orientation {
            1 => img, // Normal
            2 => img.fliph(), // Flip horizontal
            3 => img.rotate180(), // Rotate 180
            4 => img.flipv(), // Flip vertical
            5 => img.rotate90().fliph(), // Rotate 90 CW + flip horizontal
            6 => img.rotate90(), // Rotate 90 CW
            7 => img.rotate270().fliph(), // Rotate 270 CW + flip horizontal
            8 => img.rotate270(), // Rotate 270 CW
            _ => img,
        }
    }
    
    fn get_texture(&mut self, ctx: &egui::Context, path: &PathBuf) -> Option<TextureHandle> {
        if let Some(tex) = self.texture_cache.get(path) {
            return Some(tex.clone());
        }
        
        if let Some(img) = self.load_image(path) {
            let tex = ctx.load_texture(
                path.to_string_lossy(),
                (*img).clone(),
                TextureOptions::LINEAR,
            );
            self.texture_cache.insert(path.clone(), tex.clone());
            return Some(tex);
        }
        None
    }
    
    fn blend_images(&self, img_a: &ColorImage, img_b: &ColorImage, alpha: f32) -> ColorImage {
        if alpha <= 0.0 { return img_a.clone(); }
        if alpha >= 1.0 { return img_b.clone(); }
        
        let size = img_a.size;
        let mut pixels = Vec::with_capacity(size[0] * size[1] * 4);
        
        for (pa, pb) in img_a.pixels.iter().zip(img_b.pixels.iter()) {
            let r = (pa.r() as f32 * (1.0 - alpha) + pb.r() as f32 * alpha) as u8;
            let g = (pa.g() as f32 * (1.0 - alpha) + pb.g() as f32 * alpha) as u8;
            let b = (pa.b() as f32 * (1.0 - alpha) + pb.b() as f32 * alpha) as u8;
            let a = (pa.a() as f32 * (1.0 - alpha) + pb.a() as f32 * alpha) as u8;
            pixels.push(egui::Color32::from_rgba_unmultiplied(r, g, b, a));
        }
        
        ColorImage { size, pixels }
    }
    
    fn navigate(&mut self, delta: i32) {
        let new_idx = (self.current_index as i32 + delta)
            .max(0)
            .min(self.matching_images.len() as i32 - 1) as usize;
        
        if new_idx != self.current_index {
            self.current_index = new_idx;
            self.preload_adjacent();
        }
    }
    
    fn current_paths(&self) -> Vec<Option<PathBuf>> {
        if self.matching_images.is_empty() {
            vec![]
        } else {
            self.matching_images[self.current_index].1.clone()
        }
    }
}

impl eframe::App for DifferPixApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Preload images in background
        if !self.preload_paths.is_empty() {
            let path = self.preload_paths.remove(0);
            let _ = self.load_image(&path);
            ctx.request_repaint(); // Continue loading
        }
        
        // Handle keyboard
        ctx.input(|i| {
            if i.key_pressed(egui::Key::A) || i.key_pressed(egui::Key::ArrowLeft) {
                self.navigate(-1);
            }
            if i.key_pressed(egui::Key::D) || i.key_pressed(egui::Key::ArrowRight) {
                self.navigate(1);
            }
            if i.key_pressed(egui::Key::Tab) {
                self.is_flipped = !self.is_flipped;
            }
            if i.key_pressed(egui::Key::R) {
                self.zoom = 1.0;
                self.pan_offset = Vec2::ZERO;
            }
        });
        
        // Top toolbar
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let labels = ["Original", "Model 1", "Model 2"];
                for i in 0..3 {
                    let text = if i < self.directories.len() && self.directories[i].exists() {
                        self.directories[i].file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| labels[i].to_string())
                    } else {
                        labels[i].to_string()
                    };
                    
                    if ui.button(format!("📁 {}", text)).clicked() {
                        self.load_directory(i);
                    }
                }
                
                ui.separator();
                
                if !self.matching_images.is_empty() {
                    if ui.button("◀ Prev").clicked() { self.navigate(-1); }
                    ui.label(format!("{} / {}", self.current_index + 1, self.matching_images.len()));
                    if ui.button("Next ▶").clicked() { self.navigate(1); }
                    
                    if ui.button("⟲ Reset").clicked() {
                        self.zoom = 1.0;
                        self.pan_offset = Vec2::ZERO;
                    }
                }
                
                ui.separator();
                
                ui.selectable_value(&mut self.view_mode, ViewMode::Multi, "Multi");
                ui.selectable_value(&mut self.view_mode, ViewMode::Compare, "Compare");
            });
        });
        
        // Bottom status bar
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if !self.matching_images.is_empty() {
                    ui.label(format!("📄 {}", self.matching_images[self.current_index].0));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!("Zoom: {:.0}%", self.zoom * 100.0));
                    ui.label("DifferPix Rust");
                });
            });
        });
        
        // Main content
        egui::CentralPanel::default().show(ctx, |ui| {
            match self.view_mode {
                ViewMode::Multi => self.show_multi_view(ui, ctx),
                ViewMode::Compare => self.show_compare_view(ui, ctx),
            }
        });
    }
}

impl DifferPixApp {
    fn show_multi_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let paths = self.current_paths();
        let panel_count = paths.len().min(3);
        
        if panel_count == 0 {
            ui.centered_and_justified(|ui| {
                ui.label("Select directories to compare images");
            });
            return;
        }
        
        let available_size = ui.available_size();
        let panel_width = (available_size.x - 8.0 * (panel_count as f32 - 1.0)) / panel_count as f32;
        
        ui.horizontal(|ui| {
            let labels = ["Original", "Model 1", "Model 2"];
            for (i, path) in paths.iter().take(3).enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(panel_width);
                    
                    // Title
                    ui.colored_label(egui::Color32::from_rgb(0, 122, 204), labels[i]);
                    
                    // Image
                    let (response, painter) = ui.allocate_painter(
                        Vec2::new(panel_width, available_size.y - 30.0),
                        Sense::drag(),
                    );
                    
                    painter.rect_filled(response.rect, 4.0, egui::Color32::from_gray(30));
                    
                    if let Some(p) = path {
                        if let Some(tex) = self.get_texture(ctx, p) {
                            let img_size = tex.size_vec2();
                            let scale = (response.rect.width() / img_size.x)
                                .min(response.rect.height() / img_size.y)
                                * self.zoom;
                            
                            let scaled_size = img_size * scale;
                            let center = response.rect.center() + self.pan_offset;
                            let img_rect = Rect::from_center_size(center, scaled_size);
                            
                            painter.image(tex.id(), img_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), egui::Color32::WHITE);
                        }
                    }
                    
                    // Handle zoom/pan on this panel
                    if response.dragged() {
                        self.pan_offset += response.drag_delta();
                    }
                    
                    // Mouse-centered zoom
                    let scroll = ui.input(|i| i.raw_scroll_delta.y);
                    if response.hovered() && scroll != 0.0 {
                        if let Some(mouse_pos) = ui.input(|i| i.pointer.hover_pos()) {
                            let old_zoom = self.zoom;
                            self.zoom = (self.zoom * (1.0 + scroll * 0.002)).clamp(0.1, 10.0);
                            
                            // Adjust pan to keep mouse point stationary
                            let center = response.rect.center();
                            let mouse_offset = mouse_pos - center - self.pan_offset;
                            let zoom_factor = self.zoom / old_zoom;
                            self.pan_offset -= mouse_offset * (zoom_factor - 1.0);
                        }
                    }
                });
            }
        });
    }
    
    fn show_compare_view(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Controls
        ui.horizontal(|ui| {
            ui.label("Compare:");
            if ui.selectable_label(self.compare_pair == (0, 1), "Orig↔M1").clicked() {
                self.compare_pair = (0, 1);
            }
            if ui.selectable_label(self.compare_pair == (0, 2), "Orig↔M2").clicked() {
                self.compare_pair = (0, 2);
            }
            if ui.selectable_label(self.compare_pair == (1, 2), "M1↔M2").clicked() {
                self.compare_pair = (1, 2);
            }
            
            ui.separator();
            
            ui.label("Blend:");
            ui.add(egui::Slider::new(&mut self.blend_amount, 0.0..=1.0).show_value(false));
            ui.label(format!("{:.0}%", self.blend_amount * 100.0));
            
            ui.separator();
            
            if ui.toggle_value(&mut self.is_flipped, "⇄ Flip (Tab)").changed() {
                // Already toggled
            }
        });
        
        // Blended image
        let paths = self.current_paths();
        let (idx_a, idx_b) = self.compare_pair;
        
        let path_a = paths.get(idx_a).and_then(|p| p.clone());
        let path_b = paths.get(idx_b).and_then(|p| p.clone());
        
        let actual_blend = if self.is_flipped {
            if self.blend_amount < 0.5 { 1.0 } else { 0.0 }
        } else {
            self.blend_amount
        };
        
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::drag());
        painter.rect_filled(response.rect, 4.0, egui::Color32::from_gray(30));
        
        // Fast path: show single image at endpoints
        let tex_to_show = if actual_blend <= 0.01 {
            path_a.as_ref().and_then(|p| self.get_texture(ctx, p))
        } else if actual_blend >= 0.99 {
            path_b.as_ref().and_then(|p| self.get_texture(ctx, p))
        } else {
            // Blend images
            if let (Some(pa), Some(pb)) = (&path_a, &path_b) {
                if let (Some(img_a), Some(img_b)) = (self.load_image(pa), self.load_image(pb)) {
                    let blended = self.blend_images(&img_a, &img_b, actual_blend);
                    let tex = ctx.load_texture("blended", blended, TextureOptions::LINEAR);
                    Some(tex)
                } else {
                    None
                }
            } else {
                None
            }
        };
        
        if let Some(tex) = tex_to_show {
            let img_size = tex.size_vec2();
            let scale = (response.rect.width() / img_size.x)
                .min(response.rect.height() / img_size.y)
                * self.zoom;
            
            let scaled_size = img_size * scale;
            let center = response.rect.center() + self.pan_offset;
            let img_rect = Rect::from_center_size(center, scaled_size);
            
            painter.image(tex.id(), img_rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), egui::Color32::WHITE);
        }
        
        // Handle zoom/pan
        if response.dragged() {
            self.pan_offset += response.drag_delta();
        }
        
        // Mouse-centered zoom
        let scroll = ui.input(|i| i.raw_scroll_delta.y);
        if response.hovered() && scroll != 0.0 {
            if let Some(mouse_pos) = ui.input(|i| i.pointer.hover_pos()) {
                let old_zoom = self.zoom;
                self.zoom = (self.zoom * (1.0 + scroll * 0.002)).clamp(0.1, 10.0);
                
                // Adjust pan to keep mouse point stationary
                let center = response.rect.center();
                let mouse_offset = mouse_pos - center - self.pan_offset;
                let zoom_factor = self.zoom / old_zoom;
                self.pan_offset -= mouse_offset * (zoom_factor - 1.0);
            }
        }
    }
}
