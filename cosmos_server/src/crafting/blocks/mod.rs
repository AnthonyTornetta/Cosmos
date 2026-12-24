//! Blocks used for crafting things

use bevy::prelude::*;
use cosmos_core::{
    crafting::recipes::{RecipeItem, basic_fabricator::BasicFabricatorRecipe},
    inventory::{Inventory, itemstack::ItemShouldHaveData},
    item::Item,
    registry::Registry,
};

mod advanced_fabricator;
pub mod basic_fabricator;

/// Crafts up to `quantity` items with this recipe, taking the inputs from and putting the
/// products into the same inventory.
///
/// The caller must make sure the inventory contains enough inputs to craft `quantity` items.
///
/// Returns the amount crafted, and the amount that couldn't be crafted because the inventory
/// ran out of space.
fn craft_from_inventory(
    recipe: &BasicFabricatorRecipe,
    quantity: u32,
    inventory: &mut Inventory,
    items: &Registry<Item>,
    commands: &mut Commands,
    needs_data: &ItemShouldHaveData,
) -> (u32, u32) {
    let item = items.from_numeric_id(recipe.output.item);

    let mut leftover = quantity;
    let mut last_leftover = 0;
    let mut total_qty_crafted = 0;

    // Using up the inputs can free up space for more products, so keep going until no more fit.
    while leftover != 0 && last_leftover != leftover {
        last_leftover = leftover;
        let max_can_be_inserted = inventory.max_quantity_can_be_inserted(item);

        let this_qty_crafted = leftover.min(max_can_be_inserted);
        // Ensures always a whole amount is crafted
        let this_qty_crafted = (this_qty_crafted / recipe.output.quantity as u32) * recipe.output.quantity as u32;
        let input_multiplier = this_qty_crafted / recipe.output.quantity as u32;

        leftover -= this_qty_crafted;
        total_qty_crafted += this_qty_crafted;

        if this_qty_crafted == 0 {
            break;
        }

        for input in recipe.inputs.iter() {
            let RecipeItem::Item(input_item) = input.item;
            let input_item = items.from_numeric_id(input_item);
            let (input_leftover, _) =
                inventory.take_and_remove_item(input_item, input.quantity as usize * input_multiplier as usize, commands);
            assert_eq!(
                input_leftover, 0,
                "Invalid crafting occurred! Input Leftover ({input_leftover}) != 0"
            );
        }

        let (this_leftover, _) = inventory.insert_item(item, this_qty_crafted as u16, commands, needs_data);
        assert_eq!(
            this_leftover, 0,
            "Invalid crafting occured! Unable to insert all products! ({this_leftover} leftover)"
        );
    }

    (total_qty_crafted, leftover)
}

pub(super) fn register(app: &mut App) {
    basic_fabricator::register(app);
    advanced_fabricator::register(app);
}
