use bevy::math::Vec3;
use cosmos_core::physics::location::{Location, Sector, SectorUnit};

use crate::commands::prelude::ArgumentError;

/// Sent when a location needs to be resolved against the sender's location, but the sender
/// has none (such as the server console).
pub const RELATIVE_LOCATION_ERROR: &str = "You have no location, so you must specify every coordinate (sector + local) without using ~.";

/// The format a location is parsed in a command. Should be shown to the user when a command takes a
/// location argument.
pub const LOCATION_COMMAND_HELP: &str = "([sx] [sy] [sz] ([x] [y] [z]))";

#[derive(Clone, Copy, Debug, Default)]
pub struct CommandLocation {
    sector: CommandSectorCoordinate,
    local: CommandCoordinate,
}

impl CommandLocation {
    pub fn to_location(self, sender_loc: Option<&Location>) -> Option<Location> {
        let sector = self.sector.to_location(sender_loc.map(|x| x.sector))?;
        let local = self.local.to_location(sender_loc.map(|x| x.local))?;
        Some(Location::new(local, sector))
    }
}

#[derive(Clone, Copy, Debug)]
pub enum CommandSectorUnit {
    Relative(SectorUnit),
    Absolute(SectorUnit),
}

impl Default for CommandSectorUnit {
    fn default() -> Self {
        Self::Relative(0)
    }
}

impl CommandSectorUnit {
    pub fn to_location(self, base_unit: Option<SectorUnit>) -> Option<SectorUnit> {
        match self {
            Self::Absolute(a) => Some(a),
            Self::Relative(r) => base_unit.map(|u| u + r),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CommandSectorCoordinate {
    pub x: CommandSectorUnit,
    pub y: CommandSectorUnit,
    pub z: CommandSectorUnit,
}

impl CommandSectorCoordinate {
    pub fn to_location(self, base_unit: Option<Sector>) -> Option<Sector> {
        let x = self.x.to_location(base_unit.map(|v| v.x()))?;
        let y = self.y.to_location(base_unit.map(|v| v.y()))?;
        let z = self.z.to_location(base_unit.map(|v| v.z()))?;
        Some(Sector::new(x, y, z))
    }
}

#[derive(Clone, Copy, Debug)]
pub enum CommandLocalUnit {
    Relative(f32),
    Absolute(f32),
}

impl Default for CommandLocalUnit {
    fn default() -> Self {
        Self::Relative(0.0)
    }
}

impl CommandLocalUnit {
    pub fn to_location(self, base_unit: Option<f32>) -> Option<f32> {
        match self {
            Self::Absolute(a) => Some(a),
            Self::Relative(r) => base_unit.map(|u| u + r),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CommandCoordinate {
    pub x: CommandLocalUnit,
    pub y: CommandLocalUnit,
    pub z: CommandLocalUnit,
}

impl CommandCoordinate {
    pub fn to_location(self, base_unit: Option<Vec3>) -> Option<Vec3> {
        let x = self.x.to_location(base_unit.map(|v| v.x))?;
        let y = self.y.to_location(base_unit.map(|v| v.y))?;
        let z = self.z.to_location(base_unit.map(|v| v.z))?;
        Some(Vec3::new(x, y, z))
    }
}

fn parse_sector(sector_unit: &mut CommandSectorUnit, arg: &str, arg_index: usize) -> Result<(), ArgumentError> {
    let (relative, arg) = match arg.strip_prefix('~') {
        Some(rest) => (true, rest),
        None => (false, arg),
    };

    let coord = if relative && arg.is_empty() {
        0
    } else {
        arg.parse::<SectorUnit>().map_err(|_| ArgumentError::InvalidType {
            arg_index: arg_index as u32,
            type_name: "SectorUnit".into(),
        })?
    };

    *sector_unit = if relative {
        CommandSectorUnit::Relative(coord)
    } else {
        CommandSectorUnit::Absolute(coord)
    };
    Ok(())
}

fn parse_local(coordinate_unit: &mut CommandLocalUnit, arg: &str, arg_index: usize) -> Result<(), ArgumentError> {
    let (relative, arg) = match arg.strip_prefix('~') {
        Some(rest) => (true, rest),
        None => (false, arg),
    };

    let coord = if relative && arg.is_empty() {
        0.0
    } else {
        arg.parse::<f32>().map_err(|_| ArgumentError::InvalidType {
            arg_index: arg_index as u32,
            type_name: "f32".into(),
        })?
    };

    *coordinate_unit = if relative {
        CommandLocalUnit::Relative(coord)
    } else {
        CommandLocalUnit::Absolute(coord)
    };
    Ok(())
}

/// Parses an optional location from the arguments, starting at `args[start]`.
///
/// Accepted forms (each coordinate may be prefixed with `~` to be relative to the sender):
/// - nothing - the sender's location
/// - `[sx] [sy] [sz]` - a sector (local coordinates are relative to the sender)
/// - `[sx] [sy] [sz] [x] [y] [z]` - a sector + local coordinates
///
/// Returns the parsed location and how many arguments were consumed. Any arguments
/// after the location are left for the caller to handle (or reject).
pub fn parse_location(args: &[String], start: usize) -> Result<(CommandLocation, usize), ArgumentError> {
    let remaining = args.len().saturating_sub(start);

    let mut loc = CommandLocation::default();

    if remaining == 0 {
        return Ok((loc, 0));
    }

    if remaining < 3 {
        return Err(ArgumentError::TooFewArguments);
    }

    parse_sector(&mut loc.sector.x, &args[start], start)?;
    parse_sector(&mut loc.sector.y, &args[start + 1], start + 1)?;
    parse_sector(&mut loc.sector.z, &args[start + 2], start + 2)?;

    if remaining == 3 {
        return Ok((loc, 3));
    }

    if remaining < 6 {
        return Err(ArgumentError::TooFewArguments);
    }

    parse_local(&mut loc.local.x, &args[start + 3], start + 3)?;
    parse_local(&mut loc.local.y, &args[start + 4], start + 4)?;
    parse_local(&mut loc.local.z, &args[start + 5], start + 5)?;

    Ok((loc, 6))
}

/// Parses a location that must take up every argument from `args[start]` onwards.
pub fn parse_trailing_location(args: &[String], start: usize) -> Result<CommandLocation, ArgumentError> {
    let (loc, n) = parse_location(args, start)?;
    if start + n != args.len() {
        return Err(ArgumentError::TooManyArguments);
    }
    Ok(loc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(|x| x.to_owned()).collect()
    }

    #[test]
    fn empty_is_sender_location() {
        let base = Location::new(Vec3::new(1.0, 2.0, 3.0), Sector::new(4, 5, 6));
        let loc = parse_trailing_location(&args("a b"), 2).unwrap();
        assert_eq!(loc.to_location(Some(&base)), Some(base));
        assert_eq!(loc.to_location(None), None);
    }

    #[test]
    fn sector_only() {
        let base = Location::new(Vec3::new(1.0, 2.0, 3.0), Sector::new(4, 5, 6));
        let loc = parse_trailing_location(&args("x 10 ~ ~-2"), 1).unwrap();
        assert_eq!(
            loc.to_location(Some(&base)),
            Some(Location::new(Vec3::new(1.0, 2.0, 3.0), Sector::new(10, 5, 4)))
        );
    }

    #[test]
    fn sector_and_local() {
        let base = Location::new(Vec3::new(1.0, 2.0, 3.0), Sector::new(4, 5, 6));
        let loc = parse_trailing_location(&args("1 2 3 ~5 -7.5 ~"), 0).unwrap();
        assert_eq!(
            loc.to_location(Some(&base)),
            Some(Location::new(Vec3::new(6.0, -7.5, 3.0), Sector::new(1, 2, 3)))
        );
        assert_eq!(loc.to_location(None), None);
    }

    #[test]
    fn absolute_needs_no_sender() {
        let loc = parse_trailing_location(&args("1 2 3 4 5 6"), 0).unwrap();
        assert_eq!(
            loc.to_location(None),
            Some(Location::new(Vec3::new(4.0, 5.0, 6.0), Sector::new(1, 2, 3)))
        );
        // Omitted local coordinates are relative to the sender
        let loc = parse_trailing_location(&args("1 2 3"), 0).unwrap();
        assert_eq!(loc.to_location(None), None);
    }

    #[test]
    fn wrong_counts() {
        for (input, start) in [("1", 0), ("1 2", 0), ("1 2 3 4", 0), ("1 2 3 4 5", 0), ("a 1 2", 1)] {
            assert!(
                matches!(parse_trailing_location(&args(input), start), Err(ArgumentError::TooFewArguments)),
                "{input}"
            );
        }
        assert!(matches!(
            parse_trailing_location(&args("1 2 3 4 5 6 7"), 0),
            Err(ArgumentError::TooManyArguments)
        ));
    }

    #[test]
    fn invalid_type_reports_absolute_index() {
        let Err(ArgumentError::InvalidType { arg_index, .. }) = parse_trailing_location(&args("a b 1 x 3"), 2) else {
            panic!("Expected invalid type");
        };
        assert_eq!(arg_index, 3);
    }
}
