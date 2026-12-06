//! libobs と obs-frontend-api のうち、使う分だけの宣言。
//! 形は OBS 32.0.0 のヘッダ（libobs/obs.h・obs-source.h・graphics/graphics.h・frontend/api/obs-frontend-api.h）に合わせた。
//! 取り込み用の .lib を使わず、raw-dylib で OBS の DLL を直接参照する。

#![allow(non_camel_case_types, dead_code)]

use std::ffi::{c_char, c_int, c_longlong, c_void};

pub type obs_source_t = c_void;
pub type obs_scene_t = c_void;
pub type obs_sceneitem_t = c_void;
pub type obs_data_t = c_void;
pub type obs_properties_t = c_void;
pub type obs_property_t = c_void;
pub type gs_effect_t = c_void;
pub type gs_eparam_t = c_void;
pub type gs_texture_t = c_void;
pub type gs_technique_t = c_void;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

pub const LOG_ERROR: c_int = 100;
pub const LOG_WARNING: c_int = 200;
pub const LOG_INFO: c_int = 300;

pub const OBS_SOURCE_TYPE_INPUT: c_int = 0;
pub const OBS_SOURCE_VIDEO: u32 = 1 << 0;
pub const OBS_SOURCE_CUSTOM_DRAW: u32 = 1 << 3;
pub const OBS_SOURCE_DO_NOT_DUPLICATE: u32 = 1 << 7;
pub const OBS_EFFECT_DEFAULT: c_int = 0;
pub const OBS_SOURCE_SRGB: u32 = 1 << 15;

pub const OBS_COMBO_TYPE_LIST: c_int = 2;
pub const OBS_COMBO_FORMAT_STRING: c_int = 3;
pub const OBS_PATH_FILE: c_int = 0;
pub const OBS_TEXT_INFO: c_int = 3;

pub const OBS_TASK_UI: c_int = 0;

/// enum gs_color_format: GS_UNKNOWN=0, GS_A8=1, GS_R8=2, GS_RGBA=3
pub const GS_R8: c_int = 2;
pub const GS_RGBA: c_int = 3;
pub const GS_BLEND_ONE: c_int = 1;
pub const GS_BLEND_INVSRCALPHA: c_int = 5;

pub const OBS_FRONTEND_EVENT_SCENE_COLLECTION_CHANGED: c_int = 13;
pub const OBS_FRONTEND_EVENT_EXIT: c_int = 17;
pub const OBS_FRONTEND_EVENT_FINISHED_LOADING: c_int = 26;
pub const OBS_FRONTEND_EVENT_SCENE_COLLECTION_CHANGING: c_int = 34;

/// obs_source_info の先頭から video_render まで。
/// obs_register_source_s は渡した大きさの分だけ写し、残りは0で埋めるので、途中までで足りる。
#[repr(C)]
pub struct ObsSourceInfo {
    pub id: *const c_char,
    pub type_: c_int,
    pub output_flags: u32,
    pub get_name: Option<unsafe extern "C" fn(*mut c_void) -> *const c_char>,
    pub create: Option<unsafe extern "C" fn(*mut obs_data_t, *mut obs_source_t) -> *mut c_void>,
    pub destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    pub get_width: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
    pub get_height: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
    pub get_defaults: Option<unsafe extern "C" fn(*mut obs_data_t)>,
    pub get_properties: Option<unsafe extern "C" fn(*mut c_void) -> *mut obs_properties_t>,
    pub update: Option<unsafe extern "C" fn(*mut c_void, *mut obs_data_t)>,
    pub activate: Option<unsafe extern "C" fn(*mut c_void)>,
    pub deactivate: Option<unsafe extern "C" fn(*mut c_void)>,
    pub show: Option<unsafe extern "C" fn(*mut c_void)>,
    pub hide: Option<unsafe extern "C" fn(*mut c_void)>,
    pub video_tick: Option<unsafe extern "C" fn(*mut c_void, f32)>,
    pub video_render: Option<unsafe extern "C" fn(*mut c_void, *mut gs_effect_t)>,
}

/// struct vec4（libobs では __m128 を含み 16 バイト境界。ポインタで渡すので境界を合わせておく）
#[repr(C, align(16))]
#[derive(Clone, Copy, Default, Debug)]
pub struct Vec4 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

#[link(name = "obs", kind = "raw-dylib")]
extern "C" {
    pub fn bfree(ptr: *mut c_void);
    pub fn blog(level: c_int, format: *const c_char, ...);

    pub fn obs_register_source_s(info: *const ObsSourceInfo, size: usize);
    pub fn obs_queue_task(task_type: c_int, task: unsafe extern "C" fn(*mut c_void), param: *mut c_void, wait: bool);

    pub fn obs_enter_graphics();
    pub fn obs_leave_graphics();

    // データ
    pub fn obs_data_create() -> *mut obs_data_t;
    pub fn obs_data_release(data: *mut obs_data_t);
    pub fn obs_data_get_string(data: *mut obs_data_t, name: *const c_char) -> *const c_char;
    pub fn obs_data_set_string(data: *mut obs_data_t, name: *const c_char, val: *const c_char);
    pub fn obs_data_get_int(data: *mut obs_data_t, name: *const c_char) -> c_longlong;
    pub fn obs_data_set_int(data: *mut obs_data_t, name: *const c_char, val: c_longlong);
    pub fn obs_data_set_default_string(data: *mut obs_data_t, name: *const c_char, val: *const c_char);
    pub fn obs_data_set_default_int(data: *mut obs_data_t, name: *const c_char, val: c_longlong);

    // プロパティ画面
    pub fn obs_properties_create() -> *mut obs_properties_t;
    pub fn obs_properties_add_list(
        props: *mut obs_properties_t,
        name: *const c_char,
        description: *const c_char,
        combo_type: c_int,
        format: c_int,
    ) -> *mut obs_property_t;
    pub fn obs_property_list_add_string(p: *mut obs_property_t, name: *const c_char, val: *const c_char) -> usize;
    pub fn obs_properties_add_path(
        props: *mut obs_properties_t,
        name: *const c_char,
        description: *const c_char,
        path_type: c_int,
        filter: *const c_char,
        default_path: *const c_char,
    ) -> *mut obs_property_t;
    pub fn obs_properties_add_int_slider(
        props: *mut obs_properties_t,
        name: *const c_char,
        description: *const c_char,
        min: c_int,
        max: c_int,
        step: c_int,
    ) -> *mut obs_property_t;
    pub fn obs_properties_add_color_alpha(
        props: *mut obs_properties_t,
        name: *const c_char,
        description: *const c_char,
    ) -> *mut obs_property_t;
    pub fn obs_properties_add_text(
        props: *mut obs_properties_t,
        name: *const c_char,
        description: *const c_char,
        text_type: c_int,
    ) -> *mut obs_property_t;

    // ソース・シーン
    pub fn obs_source_create(
        id: *const c_char,
        name: *const c_char,
        settings: *mut obs_data_t,
        hotkey_data: *mut obs_data_t,
    ) -> *mut obs_source_t;
    pub fn obs_source_release(source: *mut obs_source_t);
    pub fn obs_source_get_ref(source: *mut obs_source_t) -> *mut obs_source_t;
    pub fn obs_source_remove(source: *mut obs_source_t);
    pub fn obs_get_source_by_name(name: *const c_char) -> *mut obs_source_t;
    pub fn obs_source_get_name(source: *const obs_source_t) -> *const c_char;
    pub fn obs_source_get_unversioned_id(source: *const obs_source_t) -> *const c_char;
    pub fn obs_source_get_settings(source: *const obs_source_t) -> *mut obs_data_t;
    pub fn obs_source_update(source: *mut obs_source_t, settings: *mut obs_data_t);
    pub fn obs_source_get_width(source: *mut obs_source_t) -> u32;
    pub fn obs_source_get_height(source: *mut obs_source_t) -> u32;
    pub fn obs_enum_scenes(enum_proc: unsafe extern "C" fn(*mut c_void, *mut obs_source_t) -> bool, param: *mut c_void);
    pub fn obs_scene_from_source(source: *const obs_source_t) -> *mut obs_scene_t;
    pub fn obs_scene_enum_items(
        scene: *mut obs_scene_t,
        callback: unsafe extern "C" fn(*mut obs_scene_t, *mut obs_sceneitem_t, *mut c_void) -> bool,
        param: *mut c_void,
    );
    pub fn obs_scene_add(scene: *mut obs_scene_t, source: *mut obs_source_t) -> *mut obs_sceneitem_t;
    pub fn obs_scene_add_group(scene: *mut obs_scene_t, name: *const c_char) -> *mut obs_sceneitem_t;
    pub fn obs_scene_get_group(scene: *mut obs_scene_t, name: *const c_char) -> *mut obs_sceneitem_t;
    pub fn obs_sceneitem_is_group(item: *mut obs_sceneitem_t) -> bool;
    pub fn obs_sceneitem_group_get_scene(group: *const obs_sceneitem_t) -> *mut obs_scene_t;
    pub fn obs_sceneitem_addref(item: *mut obs_sceneitem_t);
    pub fn obs_sceneitem_release(item: *mut obs_sceneitem_t);
    pub fn obs_sceneitem_remove(item: *mut obs_sceneitem_t);
    pub fn obs_sceneitem_get_source(item: *const obs_sceneitem_t) -> *mut obs_source_t;
    pub fn obs_sceneitem_set_pos(item: *mut obs_sceneitem_t, pos: *const Vec2);
    pub fn obs_sceneitem_get_pos(item: *const obs_sceneitem_t, pos: *mut Vec2);
    pub fn obs_sceneitem_set_scale(item: *mut obs_sceneitem_t, scale: *const Vec2);
    pub fn obs_sceneitem_get_scale(item: *const obs_sceneitem_t, scale: *mut Vec2);
    pub fn obs_sceneitem_defer_group_resize_begin(item: *mut obs_sceneitem_t);
    pub fn obs_sceneitem_defer_group_resize_end(item: *mut obs_sceneitem_t);

    // 描画
    pub fn gs_texture_create(
        width: u32,
        height: u32,
        color_format: c_int,
        levels: u32,
        data: *const *const u8,
        flags: u32,
    ) -> *mut gs_texture_t;
    pub fn gs_texture_destroy(tex: *mut gs_texture_t);
    pub fn gs_framebuffer_srgb_enabled() -> bool;
    pub fn gs_enable_framebuffer_srgb(enable: bool);
    pub fn gs_blend_state_push();
    pub fn gs_blend_state_pop();
    pub fn gs_blend_function(src: c_int, dest: c_int);
    pub fn gs_effect_create(effect_string: *const c_char, filename: *const c_char, error_string: *mut *mut c_char) -> *mut gs_effect_t;
    pub fn gs_effect_destroy(effect: *mut gs_effect_t);
    pub fn obs_get_base_effect(effect: c_int) -> *mut gs_effect_t;
    pub fn gs_effect_loop(effect: *mut gs_effect_t, name: *const c_char) -> bool;
    pub fn gs_effect_set_float(param: *mut gs_eparam_t, val: f32);
    pub fn gs_effect_set_int(param: *mut gs_eparam_t, val: c_int);
    pub fn gs_effect_set_vec2(param: *mut gs_eparam_t, val: *const Vec2);
    pub fn gs_effect_set_vec4(param: *mut gs_eparam_t, val: *const Vec4);
    pub fn gs_effect_set_texture(param: *mut gs_eparam_t, val: *mut gs_texture_t);
    pub fn gs_effect_get_param_by_name(effect: *const gs_effect_t, name: *const c_char) -> *mut gs_eparam_t;
    pub fn gs_effect_set_texture_srgb(param: *mut gs_eparam_t, val: *mut gs_texture_t);
    pub fn gs_draw_sprite(tex: *mut gs_texture_t, flip: u32, width: u32, height: u32);
    pub fn gs_matrix_push();
    pub fn gs_matrix_pop();
    pub fn gs_matrix_translate3f(x: f32, y: f32, z: f32);
    pub fn gs_matrix_scale3f(x: f32, y: f32, z: f32);
    pub fn gs_matrix_rotaa4f(x: f32, y: f32, z: f32, angle: f32);
}

#[link(name = "obs-frontend-api", kind = "raw-dylib")]
extern "C" {
    pub fn obs_frontend_add_event_callback(callback: unsafe extern "C" fn(c_int, *mut c_void), private_data: *mut c_void);
    pub fn obs_frontend_remove_event_callback(callback: unsafe extern "C" fn(c_int, *mut c_void), private_data: *mut c_void);
    pub fn obs_frontend_get_current_scene() -> *mut obs_source_t;
    /// OBS 30 以降。widget は QWidget*（OBSが持ち主になる）
    pub fn obs_frontend_add_dock_by_id(id: *const c_char, title: *const c_char, widget: *mut c_void) -> bool;
}
