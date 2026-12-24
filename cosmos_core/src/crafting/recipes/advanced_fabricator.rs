//! Shared logic for Advanced Weapons Fabricator recipes.

use bevy::prelude::{App, Message, Resource};
use serde::{Deserialize, Serialize};

use super::basic_fabricator::*;
use crate::{
    netty::sync::events::netty_event::{IdentifiableMessage, NettyMessage, SyncedMessageImpl},
    prelude::StructureBlock,
};

#[derive(Debug, Clone, Serialize, Deserialize, Default, Resource)]
/// Contains all the Advanced Weapons Fabricator recipes.
///
/// Recipes should be registered with this to be considered active.
pub struct AdvancedFabricatorRecipes(Vec<BasicFabricatorRecipe>);

impl AdvancedFabricatorRecipes {
    /// Returns true if this is a valid recipe contained in this registry
    pub fn contains(&self, recipe: &BasicFabricatorRecipe) -> bool {
        self.iter().any(|x| x == recipe)
    }

    /// Adds a recipe to the registry. This will not add duplicates.
    pub fn add_recipe(&mut self, recipe: BasicFabricatorRecipe) {
        if self.contains(&recipe) {
            return;
        }
        self.0.push(recipe);
    }

    /// Iterates over every recipe
    pub fn iter(&self) -> impl Iterator<Item = &'_ BasicFabricatorRecipe> {
        self.0.iter()
    }
}

#[derive(Message, Serialize, Deserialize, Debug, Clone)]
/// Used to sync all recipes to the connecting clients. Sent when a client joins after they have
/// loaded all the recipes.
pub struct SyncAdvancedFabricatorRecipesMessage(pub AdvancedFabricatorRecipes);

impl IdentifiableMessage for SyncAdvancedFabricatorRecipesMessage {
    fn unlocalized_name() -> &'static str {
        "cosmos:sync_advanced_fabricator_recipes"
    }
}

impl NettyMessage for SyncAdvancedFabricatorRecipesMessage {
    fn event_receiver() -> crate::netty::sync::events::netty_event::MessageReceiver {
        crate::netty::sync::events::netty_event::MessageReceiver::Client
    }
}

/// Sent to the player that uses an advanced fabricator to craft something.
#[derive(Message, Debug, Deserialize, Serialize, Clone)]
pub struct AdvancedFabricatorCraftResultMessage {
    /// The block that contains the fabricator the player is using
    pub block: StructureBlock,
    /// The recipe that was used
    pub recipe: BasicFabricatorRecipe,
    /// The quantity they crafted.
    pub quantity: u32,
    /// The id of the item crafted
    pub item_crafted: u16,
    /// The amount of items that could not be crafted
    pub leftover: u32,
}

impl IdentifiableMessage for AdvancedFabricatorCraftResultMessage {
    fn unlocalized_name() -> &'static str {
        "cosmos:advanced_fabricator_craft_result_message"
    }
}

impl NettyMessage for AdvancedFabricatorCraftResultMessage {
    fn event_receiver() -> crate::netty::sync::events::netty_event::MessageReceiver {
        crate::netty::sync::events::netty_event::MessageReceiver::Client
    }

    #[cfg(feature = "client")]
    fn needs_entity_conversion() -> bool {
        true
    }

    #[cfg(feature = "client")]
    fn convert_entities_server_to_client(self, mapping: &crate::netty::sync::mapping::NetworkMapping) -> Option<Self> {
        use crate::netty::sync::mapping::Mappable;

        let block = self.block.map_to_client(mapping).ok()?;
        Some(Self { block, ..self })
    }
}

pub(super) fn register(app: &mut App) {
    app.add_netty_message::<SyncAdvancedFabricatorRecipesMessage>()
        .add_netty_message::<AdvancedFabricatorCraftResultMessage>();
}
