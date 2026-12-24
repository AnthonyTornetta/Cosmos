//! Crafting blocks: the basic and advanced fabricators.
//!
//! Both share the same menu, and differ only in the recipes they can make.

use bevy::prelude::*;
use cosmos_core::{
    crafting::blocks::{advanced_fabricator::OpenAdvancedFabricatorMessage, basic_fabricator::OpenBasicFabricatorMessage},
    ecs::NeedsDespawned,
    netty::sync::{
        events::client_event::NettyMessageReceived,
        mapping::{Mappable, NetworkMapping},
    },
    prelude::StructureBlock,
    state::GameState,
};

mod fabricator_ui;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Reflect)]
/// Which fabricator a menu is for
enum FabricatorKind {
    Basic,
    Advanced,
}

impl FabricatorKind {
    fn title(self) -> &'static str {
        match self {
            Self::Basic => "Basic Fabricator",
            Self::Advanced => "Advanced Fabricator",
        }
    }
}

#[derive(Component, Debug, Reflect)]
/// The root of an open fabricator menu
struct OpenFabricatorMenu {
    block: StructureBlock,
    kind: FabricatorKind,
}

fn open_menu(
    q_open_menu: Query<Entity, With<OpenFabricatorMenu>>,
    mut commands: Commands,
    mut nevr_basic: MessageReader<NettyMessageReceived<OpenBasicFabricatorMessage>>,
    mut nevr_advanced: MessageReader<NettyMessageReceived<OpenAdvancedFabricatorMessage>>,
    network_mapping: Res<NetworkMapping>,
) {
    let basic = nevr_basic.read().last().map(|ev| (ev.0, FabricatorKind::Basic));
    let advanced = nevr_advanced.read().last().map(|ev| (ev.0, FabricatorKind::Advanced));

    let Some((block, kind)) = advanced.or(basic) else {
        return;
    };

    if let Ok(ent) = q_open_menu.single() {
        commands.entity(ent).insert(NeedsDespawned);
    }

    let Ok(block) = block.map_to_client(&network_mapping) else {
        error!("Bad network mapping - {block:?}");
        return;
    };

    commands.spawn((OpenFabricatorMenu { block, kind }, Name::new(format!("Open {} Menu", kind.title()))));
}

#[derive(Debug, Hash, PartialEq, Eq, Clone, SystemSet)]
enum FabricatorMenuSet {
    OpenMenu,
    PopulateMenu,
}

pub(super) fn register(app: &mut App) {
    fabricator_ui::register(app);

    app.configure_sets(Update, (FabricatorMenuSet::OpenMenu, FabricatorMenuSet::PopulateMenu).chain());

    app.add_systems(
        Update,
        open_menu.in_set(FabricatorMenuSet::OpenMenu).run_if(in_state(GameState::Playing)),
    )
    .register_type::<OpenFabricatorMenu>();
}
