//! A UI comonent that is used to select a number between a range of values using a slider.
//!
//! Similar to the HTML `input type="range"`.

use bevy::picking::hover::PickingInteraction;

use bevy::{
    prelude::*,
    window::{PrimaryWindow, Window},
};

use crate::ui::{
    UiSystemSet,
    constants::{PANEL_ACCENT, PANEL_TEXT},
};

use super::{Disabled, show_cursor::any_open_menus};

#[derive(Component, Debug, Reflect)]
#[require(Node, SliderValue)]
/// A UI component that is used to select a number between a range of values using a slider.
///
/// Similar to the HTML `input type="range"`.
pub struct Slider {
    /// Optional styles to further customize the slider
    pub slider_styles: Option<SliderStyles>,
    /// The minimum value you can slide to
    pub min: i64,
    /// The maximum value you can slide to
    pub max: i64,
    /// The color of the background bar
    pub background_color: Color,
    /// The color of the bar that represents % filled
    pub foreground_color: Color,
    /// The color of the square the user clicks to drag the bar around
    pub square_color: Color,
    /// The height the slider should be up its creation in px
    pub height: f32,
}

#[derive(Reflect, Component, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
/// The value the slider curently has selected
pub struct SliderValue(i64);

impl SliderValue {
    /// Creates a SliderValue with this initial value
    pub fn new(value: i64) -> Self {
        Self(value)
    }

    /// Gets the value currently selected
    pub fn value(&self) -> i64 {
        self.0
    }

    /// Sets the value currently selected
    ///
    /// Updating this will change the UI
    pub fn set_value(&mut self, new_val: i64) {
        self.0 = new_val;
    }
}

#[derive(Default, Debug, Reflect)]
/// Styles to further customize the slider
pub struct SliderStyles {
    /// The color of the background bar
    pub hover_background_color: Color,
    /// The color of the bar that represents % filled when the slider is pressed
    pub hover_foreground_color: Color,

    /// The color of the background bar
    pub press_background_color: Color,
    /// The color of the bar that represents % filled when the slider is pressed
    pub press_foreground_color: Color,
}

impl Default for Slider {
    fn default() -> Self {
        Self {
            background_color: Color::srgba(0.0, 0.0, 0.0, 0.4),
            foreground_color: PANEL_ACCENT,
            square_color: PANEL_TEXT,
            min: 0,
            max: 100,
            slider_styles: Default::default(),
            height: 10.0,
        }
    }
}

#[derive(Component, Default, PartialEq, Eq)]
/// True while the user is dragging this slider (from pressing on it until the mouse is released)
struct SliderDragging(bool);

#[derive(Component)]
struct SliderProgressEntites {
    empty_bar_entity: Entity,
    bar_entity: Entity,
    square_entity: Entity,
}

fn slider_percent(slider: &Slider, value: &SliderValue) -> f32 {
    if slider.max == slider.min {
        1.0
    } else {
        (value.0 as f32 - slider.min as f32) / ((slider.max) - slider.min) as f32
    }
}

const BASE_SQUARE_SIZE: f32 = 10.0;

const X_MARGIN: f32 = BASE_SQUARE_SIZE;
const Y_MARGIN: f32 = BASE_SQUARE_SIZE / 2.0;

fn on_add_slider(mut commands: Commands, mut q_added_slider: Query<(Entity, &mut Node, &Slider, &SliderValue), Added<Slider>>) {
    for (ent, mut style, slider, slider_value) in q_added_slider.iter_mut() {
        style.height = Val::Px(slider.height + BASE_SQUARE_SIZE);

        let mut bar_entity = None;
        let mut square_entity = None;
        let mut empty_bar_entity = None;

        commands
            .entity(ent)
            .insert((PickingInteraction::default(), SliderDragging::default()))
            .with_children(|p| {
                empty_bar_entity = Some(
                    p.spawn((
                        // The slider itself handles every click - its parts shouldn't steal them
                        Pickable::IGNORE,
                        BackgroundColor(slider.background_color),
                        Node {
                            width: Val::Percent(100.0),
                            height: Val::Px(slider.height),
                            border_radius: BorderRadius::MAX,
                            margin: UiRect {
                                left: Val::Px(X_MARGIN),
                                right: Val::Px(X_MARGIN),
                                top: Val::Px(Y_MARGIN),
                                bottom: Val::Px(Y_MARGIN),
                            },
                            ..Default::default()
                        },
                    ))
                    .with_children(|p| {
                        let percent_selected = slider_percent(slider, slider_value);

                        let square_size = slider.height + BASE_SQUARE_SIZE;

                        bar_entity = Some(
                            p.spawn((
                                Name::new("Slider bar"),
                                Pickable::IGNORE,
                                BackgroundColor(slider.foreground_color),
                                Node {
                                    width: Val::Percent(percent_selected),
                                    height: Val::Percent(100.0),
                                    border_radius: BorderRadius::MAX,
                                    ..Default::default()
                                },
                            ))
                            .id(),
                        );

                        square_entity = Some(
                            p.spawn((
                                Name::new("Slider square"),
                                Pickable::IGNORE,
                                BackgroundColor(slider.square_color),
                                BorderColor::all(slider.foreground_color),
                                Node {
                                    position_type: PositionType::Absolute,
                                    width: Val::Px(square_size),
                                    height: Val::Px(square_size),
                                    border: UiRect::all(Val::Px(3.0)),
                                    border_radius: BorderRadius::MAX,
                                    left: Val::Px(-BASE_SQUARE_SIZE),
                                    top: Val::Px(-BASE_SQUARE_SIZE / 2.0),
                                    ..Default::default()
                                },
                            ))
                            .id(),
                        );
                    })
                    .id(),
                );
            });

        commands.entity(ent).insert(SliderProgressEntites {
            bar_entity: bar_entity.expect("Set above"),
            square_entity: square_entity.expect("Set above"),
            empty_bar_entity: empty_bar_entity.expect("Set above"),
        });
    }
}

/// The slider's track (where the square can move) in logical pixels
fn track_bounds(node: &ComputedNode, g_trans: &UiGlobalTransform) -> Rect {
    let inv = node.inverse_scale_factor();
    let mut bounds = Rect::from_center_size(g_trans.translation * inv, node.size() * inv);
    bounds.min.x += X_MARGIN;
    bounds.max.x -= X_MARGIN;
    bounds
}

fn value_at(slider: &Slider, track: Rect, cursor_x: f32) -> i64 {
    if cursor_x <= track.min.x {
        slider.min
    } else if cursor_x >= track.max.x {
        slider.max
    } else {
        (((cursor_x - track.min.x) / (track.max.x - track.min.x)) * (slider.max as f32 - slider.min as f32) + slider.min as f32).round()
            as i64
    }
}

fn on_interact_slider(
    mut q_sliders: Query<
        (
            &PickingInteraction,
            &Slider,
            &mut SliderValue,
            &mut SliderDragging,
            &ComputedNode,
            &UiGlobalTransform,
            &SliderProgressEntites,
        ),
        Without<Disabled>,
    >,
    mut q_bg_color: Query<&mut BackgroundColor>,
    q_windows: Query<&Window, With<PrimaryWindow>>,
    mouse: Res<ButtonInput<MouseButton>>,
) {
    let cursor_pos = q_windows.single().ok().and_then(|w| w.cursor_position());

    for (interaction, slider, mut slider_value, mut dragging, node, g_trans, progress_entities) in q_sliders.iter_mut() {
        // Start dragging when pressed on the slider, and keep dragging (even if the cursor leaves
        // the slider) until the mouse is released.
        let now_dragging = if mouse.just_pressed(MouseButton::Left) {
            *interaction != PickingInteraction::None
        } else {
            dragging.0 && mouse.pressed(MouseButton::Left)
        };
        dragging.set_if_neq(SliderDragging(now_dragging));

        if now_dragging && let Some(cursor_pos) = cursor_pos {
            let new_value = value_at(slider, track_bounds(node, g_trans), cursor_pos.x);
            if slider_value.0 != new_value {
                slider_value.0 = new_value;
            }
        }

        let Some(slider_styles) = &slider.slider_styles else {
            continue;
        };

        let (background, foreground) = if now_dragging {
            (slider_styles.press_background_color, slider_styles.press_foreground_color)
        } else if *interaction != PickingInteraction::None {
            (slider_styles.hover_background_color, slider_styles.hover_foreground_color)
        } else {
            (slider.background_color, slider.foreground_color)
        };

        if let Ok(mut bg_color) = q_bg_color.get_mut(progress_entities.empty_bar_entity) {
            bg_color.set_if_neq(BackgroundColor(background));
        }
        if let Ok(mut bg_color) = q_bg_color.get_mut(progress_entities.bar_entity) {
            bg_color.set_if_neq(BackgroundColor(foreground));
        }
    }
}

fn on_change_value(
    mut q_style: Query<&mut Node>,
    // Changed<SliderValue> fails here when SliderValue isn't the default value when the slider is just created.
    q_slider_value: Query<(&SliderProgressEntites, &SliderValue, &Slider, &ComputedNode, &UiGlobalTransform)>,
) {
    for (slider_progress_entity, slider_value, slider, node, g_trans) in q_slider_value.iter() {
        let Ok(mut style) = q_style.get_mut(slider_progress_entity.bar_entity) else {
            continue;
        };

        style.width = Val::Percent(slider_percent(slider, slider_value) * 100.0);

        let Ok(mut style) = q_style.get_mut(slider_progress_entity.square_entity) else {
            continue;
        };

        let track_width = track_bounds(node, g_trans).width();

        style.left = Val::Px(track_width * slider_percent(slider, slider_value) - BASE_SQUARE_SIZE);
    }
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
/// System set the [`Slider`]` component uses. Make sure you add any [`Slider`] components before this set!
pub enum SliderUiSystemSet {
    /// Make sure you add any [`Slider`] components before this set!
    ///
    /// Sets up any [`Slider`] components added.
    AddSliderBundle,
    /// Updates the slider to contain any values that have been set via the "react" system
    HandleReactValues,
    /// Sends user events from the various [`Slider`] components.
    SliderInteraction,
    /// Sends user events from the various [`Slider`] components.
    UpdateSliderDisplay,
}

pub(super) fn register(app: &mut App) {
    app.configure_sets(
        Update,
        (
            SliderUiSystemSet::AddSliderBundle,
            SliderUiSystemSet::HandleReactValues,
            SliderUiSystemSet::SliderInteraction,
            SliderUiSystemSet::UpdateSliderDisplay,
        )
            .chain()
            .in_set(UiSystemSet::DoUi),
    )
    .add_systems(
        Update,
        (
            on_add_slider.in_set(SliderUiSystemSet::AddSliderBundle),
            on_interact_slider
                .in_set(SliderUiSystemSet::SliderInteraction)
                .run_if(any_open_menus),
            on_change_value.in_set(SliderUiSystemSet::UpdateSliderDisplay),
        ),
    )
    .register_type::<SliderValue>()
    .register_type::<Slider>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_at_clamps_and_rounds_along_the_track() {
        let slider = Slider {
            min: 10,
            max: 20,
            ..Default::default()
        };
        let track = Rect::new(100.0, 0.0, 200.0, 10.0);

        assert_eq!(value_at(&slider, track, 50.0), 10);
        assert_eq!(value_at(&slider, track, 150.0), 15);
        assert_eq!(value_at(&slider, track, 156.0), 16);
        assert_eq!(value_at(&slider, track, 500.0), 20);
    }
}
