//! The energy and speed arcs shown around the middle of the screen while piloting

use std::collections::VecDeque;

use bevy::{
    prelude::*,
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
    ui_render::prelude::{MaterialNode, UiMaterial, UiMaterialPlugin},
};
use bevy_rapier3d::dynamics::Velocity;
use cosmos_core::{
    ecs::NeedsDespawned,
    netty::client::LocalPlayer,
    structure::{
        ship::{pilot::Pilot, speed::ShipSpeedLimit},
        systems::{StructureSystems, energy_storage_system::EnergyStorageSystem},
    },
};

use crate::ui::{
    constants::{NEGATIVE_COLOR, PANEL_ACCENT, PANEL_MUTED_TEXT, PANEL_TEXT, POSITIVE_COLOR},
    font::DefaultFont,
    format::{format_energy, format_power},
};

/// How far the arcs are from the middle of the screen (px). Far enough that the missile lock-on
/// brackets never reach them.
const ARC_RADIUS: f32 = 250.0;
const ARC_THICKNESS: f32 = 5.0;
/// How far above and below the horizontal each arc reaches
const ARC_HALF_SPAN: f32 = 55.0_f32.to_radians();
/// The square the arcs are drawn in
const ARC_BOX: f32 = (ARC_RADIUS + ARC_THICKNESS) * 2.0 + 10.0;
/// Space between an arc and its labels
const LABEL_GAP: f32 = 14.0;

const ENERGY_COLOR: Color = Color::srgb(1.0, 0.851, 0.4);
const TRACK_COLOR: Color = Color::srgba(1.0, 1.0, 1.0, 0.14);
const SHADOW: TextShadow = TextShadow {
    offset: Vec2::new(0.0, 2.0),
    color: Color::srgba(0.0, 0.0, 0.0, 0.8),
};

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
/// One partly-filled arc, drawn by `hud_arc.wesl`
struct HudArcMaterial {
    #[uniform(0)]
    fill_color: Vec4,
    #[uniform(1)]
    track_color: Vec4,
    /// x: side (-1 = left, 1 = right), y: how full [0, 1], z: radius (px), w: thickness (px)
    #[uniform(2)]
    params: Vec4,
    /// x: half the arc's angle (radians)
    #[uniform(3)]
    extra: Vec4,
}

impl UiMaterial for HudArcMaterial {
    fn fragment_shader() -> ShaderRef {
        "cosmos/shaders/hud_arc.wesl".into()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gauge {
    /// Left side
    Energy,
    /// Right side
    Speed,
}

impl Gauge {
    fn side(self) -> f32 {
        match self {
            Self::Energy => -1.0,
            Self::Speed => 1.0,
        }
    }

    fn color(self) -> Color {
        match self {
            Self::Energy => ENERGY_COLOR,
            Self::Speed => PANEL_ACCENT,
        }
    }
}

#[derive(Component)]
struct StatsNodes;

#[derive(Component)]
struct GaugeArc(Gauge);

/// The gauge's current value, beside the middle of its arc
#[derive(Component)]
struct CurrentLabel(Gauge);

/// The gauge's maximum value, above the top of its arc
#[derive(Component)]
struct MaxLabel(Gauge);

/// How fast the ship's energy is going up or down, under the energy's current value
#[derive(Component)]
struct EnergyDeltaLabel;

/// How long the energy change rate is averaged over, so it doesn't flicker
const ENERGY_DELTA_WINDOW_SECS: f32 = 1.0;

#[derive(Component, Default)]
/// Recent (time, energy) samples of the piloted ship, for working out how fast energy is changing
struct EnergyHistory {
    ship: Option<Entity>,
    samples: VecDeque<(f32, f32)>,
}

impl EnergyHistory {
    /// Records the energy at this time and returns how fast it's changing (kJ/s = kW), once
    /// there's enough history to tell
    fn record(&mut self, ship: Entity, time: f32, energy: f32) -> Option<f32> {
        if self.ship != Some(ship) {
            self.ship = Some(ship);
            self.samples.clear();
        }

        self.samples.push_back((time, energy));
        while self.samples.front().is_some_and(|(t, _)| time - t > ENERGY_DELTA_WINDOW_SECS) {
            self.samples.pop_front();
        }

        let (first_time, first_energy) = *self.samples.front()?;
        let elapsed = time - first_time;
        // Too little history and the rate is mostly noise
        (elapsed >= ENERGY_DELTA_WINDOW_SECS * 0.25).then_some((energy - first_energy) / elapsed)
    }
}

fn create_nodes(
    mut commands: Commands,
    font: Res<DefaultFont>,
    mut materials: ResMut<Assets<HudArcMaterial>>,
    q_became_pilot: Query<(), (With<LocalPlayer>, Added<Pilot>)>,
) {
    if q_became_pilot.is_empty() {
        return;
    }

    let text_font = |size: f32| TextFont {
        font: font.get().into(),
        font_size: FontSize::Px(size),
        ..Default::default()
    };

    // Where the top end of each arc is, measured from the middle
    let top_dx = ARC_RADIUS * ARC_HALF_SPAN.cos();
    let top_dy = ARC_RADIUS * ARC_HALF_SPAN.sin();
    let middle = ARC_BOX / 2.0;
    // From the box's edge to just past the outside of an arc
    let beside_arc = middle - ARC_RADIUS - LABEL_GAP;

    commands
        .spawn((
            Name::new("Ship stats ui"),
            StatsNodes,
            EnergyHistory::default(),
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..Default::default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|p| {
            p.spawn((
                Name::new("Flight arcs"),
                Node {
                    width: Val::Px(ARC_BOX),
                    height: Val::Px(ARC_BOX),
                    flex_shrink: 0.0,
                    ..Default::default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|p| {
                for gauge in [Gauge::Energy, Gauge::Speed] {
                    p.spawn((
                        Name::new(format!("{gauge:?} arc")),
                        GaugeArc(gauge),
                        MaterialNode(materials.add(HudArcMaterial {
                            fill_color: LinearRgba::from(gauge.color()).to_vec4(),
                            track_color: LinearRgba::from(TRACK_COLOR).to_vec4(),
                            params: Vec4::new(gauge.side(), 0.0, ARC_RADIUS, ARC_THICKNESS),
                            extra: Vec4::new(ARC_HALF_SPAN, 0.0, 0.0, 0.0),
                        })),
                        Node {
                            position_type: PositionType::Absolute,
                            width: Val::Percent(100.0),
                            height: Val::Percent(100.0),
                            ..Default::default()
                        },
                        Pickable::IGNORE,
                    ));

                    // Current value - its first line is centered on the arc's middle
                    let (left, right, align) = match gauge {
                        Gauge::Energy => (Val::Auto, Val::Px(ARC_BOX - beside_arc), AlignItems::FlexEnd),
                        Gauge::Speed => (Val::Px(ARC_BOX - beside_arc), Val::Auto, AlignItems::FlexStart),
                    };
                    p.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left,
                            right,
                            top: Val::Px(middle - 13.0),
                            flex_direction: FlexDirection::Column,
                            align_items: align,
                            ..Default::default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|p| {
                        p.spawn((
                            CurrentLabel(gauge),
                            Text::new(""),
                            text_font(22.0),
                            TextColor(PANEL_TEXT),
                            SHADOW,
                            Pickable::IGNORE,
                        ))
                        .with_children(|p| {
                            p.spawn((TextSpan::new(""), text_font(14.0), TextColor(PANEL_MUTED_TEXT)));
                        });

                        if gauge == Gauge::Energy {
                            p.spawn((
                                EnergyDeltaLabel,
                                Text::new(""),
                                text_font(14.0),
                                TextColor(PANEL_MUTED_TEXT),
                                SHADOW,
                                Pickable::IGNORE,
                            ));
                        }
                    });

                    // Max value - just above the top end of the arc
                    let (left, right) = match gauge {
                        Gauge::Energy => (Val::Auto, Val::Px(middle + top_dx)),
                        Gauge::Speed => (Val::Px(middle + top_dx), Val::Auto),
                    };
                    p.spawn((
                        MaxLabel(gauge),
                        Text::new(""),
                        text_font(14.0),
                        TextColor(PANEL_MUTED_TEXT),
                        SHADOW,
                        Node {
                            position_type: PositionType::Absolute,
                            left,
                            right,
                            bottom: Val::Px(middle + top_dy + 8.0),
                            ..Default::default()
                        },
                        Pickable::IGNORE,
                    ));
                }
            });
        });
}

/// The value, unit and how full the arc is for this gauge
struct GaugeReading {
    current: String,
    unit: &'static str,
    max: String,
    fill: f32,
}

fn energy_reading(ess: &EnergyStorageSystem) -> GaugeReading {
    let capacity = ess.get_capacity();
    let fill = if capacity > 0.0 {
        (ess.get_energy() / capacity).clamp(0.0, 1.0)
    } else {
        0.0
    };

    GaugeReading {
        current: format!("{}", (fill * 100.0).round()),
        unit: "%",
        max: format_energy(capacity),
        fill,
    }
}

fn speed_reading(speed: f32, limit: Option<f32>) -> GaugeReading {
    GaugeReading {
        current: format!("{}", speed.round()),
        unit: " m/s",
        max: limit.map(|l| format!("{} m/s", l.round())).unwrap_or_default(),
        fill: limit.filter(|l| *l > 0.0).map(|l| (speed / l).clamp(0.0, 1.0)).unwrap_or(0.0),
    }
}

fn update_nodes(
    piloting: Query<&Pilot, With<LocalPlayer>>,
    q_piloting: Query<(&Velocity, &StructureSystems, Option<&ShipSpeedLimit>)>,
    q_energy_storage_system: Query<&EnergyStorageSystem>,
    q_arcs: Query<(&GaugeArc, &MaterialNode<HudArcMaterial>)>,
    mut materials: ResMut<Assets<HudArcMaterial>>,
    q_current: Query<(Entity, &CurrentLabel)>,
    q_max: Query<(Entity, &MaxLabel)>,
    q_delta: Query<Entity, With<EnergyDeltaLabel>>,
    mut q_history: Query<&mut EnergyHistory>,
    time: Res<Time>,
    mut writer: TextUiWriter,
) {
    let Ok(piloting) = piloting.single() else {
        return;
    };

    let Ok((velocity, systems, speed_limit)) = q_piloting.get(piloting.entity) else {
        return;
    };

    let ess = systems.query(&q_energy_storage_system).ok();
    let energy = ess.map(energy_reading);
    let energy_delta = ess.and_then(|ess| {
        q_history
            .single_mut()
            .ok()?
            .record(piloting.entity, time.elapsed_secs(), ess.get_energy())
    });
    let speed = speed_reading(velocity.linear.length(), speed_limit.map(|x| x.0));

    let reading = |gauge: Gauge| match gauge {
        Gauge::Energy => energy.as_ref(),
        Gauge::Speed => Some(&speed),
    };

    for (arc, material) in q_arcs.iter() {
        let fill = reading(arc.0).map(|r| r.fill).unwrap_or(0.0);
        // Only touch the material when it changes, since that re-uploads it to the GPU
        if materials.get(&material.0).is_some_and(|m| m.params.y != fill)
            && let Some(mut m) = materials.get_mut(&material.0)
        {
            m.params.y = fill;
        }
    }

    for (ent, label) in q_current.iter() {
        let Some(reading) = reading(label.0) else {
            continue;
        };

        if writer.text(ent, 0).as_str() != reading.current {
            *writer.text(ent, 0) = reading.current.clone();
        }
        if writer.text(ent, 1).as_str() != reading.unit {
            *writer.text(ent, 1) = reading.unit.into();
        }
    }

    for (ent, label) in q_max.iter() {
        let Some(reading) = reading(label.0) else {
            continue;
        };

        if writer.text(ent, 0).as_str() != reading.max {
            *writer.text(ent, 0) = reading.max.clone();
        }
    }

    for ent in q_delta.iter() {
        let (text, color) = energy_delta_text(energy_delta);

        if writer.text(ent, 0).as_str() != text {
            *writer.text(ent, 0) = text;
            writer.color(ent, 0).0 = color;
        }
    }
}

/// e.g. "+1.20 MW" in green while charging, "-350 kW" in red while draining
fn energy_delta_text(kilowatts: Option<f32>) -> (String, Color) {
    let Some(kilowatts) = kilowatts else {
        return (String::new(), PANEL_MUTED_TEXT);
    };

    let text = format_power(kilowatts);
    if text.starts_with('-') {
        (text, NEGATIVE_COLOR)
    } else if text.starts_with("0 ") {
        (text, PANEL_MUTED_TEXT)
    } else {
        (format!("+{text}"), POSITIVE_COLOR)
    }
}

fn despawn_nodes(
    mut removed_pilot: RemovedComponents<Pilot>,
    q_local_player: Query<(), With<LocalPlayer>>,
    q_stats_nodes: Query<Entity, With<StatsNodes>>,
    mut commands: Commands,
) {
    for ent in removed_pilot.read() {
        if q_local_player.contains(ent) {
            for stats_node in q_stats_nodes.iter() {
                commands.entity(stats_node).insert(NeedsDespawned);
            }
        }
    }
}

pub(super) fn register(app: &mut App) {
    app.add_plugins(UiMaterialPlugin::<HudArcMaterial>::default())
        .add_systems(Update, (create_nodes, update_nodes, despawn_nodes).chain());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_fills_against_the_limit_and_shows_it_as_the_max() {
        let reading = speed_reading(175.4, Some(350.0));
        assert_eq!(reading.current, "175");
        assert_eq!(reading.max, "350 m/s");
        assert!((reading.fill - 0.501).abs() < 0.01);

        // Over the limit (e.g. it just dropped near a planet) stays full
        assert_eq!(speed_reading(400.0, Some(50.0)).fill, 1.0);

        // Before the server has sent the limit, there's nothing to fill against
        let unknown = speed_reading(100.0, None);
        assert_eq!(unknown.fill, 0.0);
        assert_eq!(unknown.max, "");
    }

    #[test]
    fn update_nodes_has_no_conflicting_queries() {
        // Bevy only checks this when the system is set up, which panics if two parameters
        // conflict (e.g. a `Text` query alongside `TextUiWriter`)
        let mut world = World::new();
        let mut system = IntoSystem::into_system(update_nodes);
        system.initialize(&mut world);
    }

    #[test]
    fn energy_delta_is_averaged_and_signed() {
        let ship = Entity::from_bits(1);
        let mut history = EnergyHistory::default();

        // Not enough history yet
        assert_eq!(history.record(ship, 0.0, 1000.0), None);
        // Gained 500 kJ over 0.5s = 1 MW
        assert_eq!(history.record(ship, 0.5, 1500.0), Some(1000.0));
        assert_eq!(energy_delta_text(Some(1000.0)), ("+1.00 MW".into(), POSITIVE_COLOR));
        assert_eq!(energy_delta_text(Some(-350.0)), ("-350 kW".into(), NEGATIVE_COLOR));
        assert_eq!(energy_delta_text(Some(0.1)).0, "0 kW");

        // Switching ships starts over
        assert_eq!(history.record(Entity::from_bits(2), 0.6, 0.0), None);
    }
}
