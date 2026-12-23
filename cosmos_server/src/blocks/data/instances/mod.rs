use bevy::app::App;

mod dye_machine;
mod railgun;
mod shop;
mod storage;

pub(super) fn register(app: &mut App) {
    dye_machine::register(app);
    shop::register(app);
    storage::register(app);
    railgun::register(app);
}
