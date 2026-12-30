use frustum_brick::{Brick, Error, Height, Shape};

fn rejects(part: Brick, error: Error) {
    assert_eq!(part.mesh().unwrap_err(), error);
    assert_eq!(part.print_mesh().unwrap_err(), error);
}

#[test]
fn rejects_invalid_grid_orientation_and_dimensions() {
    rejects(Brick::new(0, 4), Error::InvalidSize);
    rejects(Brick::new(1, 33), Error::InvalidSize);
    rejects(
        Brick {
            direction: 4,
            ..Brick::default()
        },
        Error::InvalidDirection,
    );
    let mut part = Brick::default();
    part.dimensions.clearance = part.dimensions.pitch;
    rejects(part, Error::InvalidDimensions);
    part.dimensions.clearance = 0.0;
    for angle in [-1.0, 90.0, f64::NAN] {
        part.dimensions.angle_degrees = angle;
        rejects(part, Error::InvalidDimensions);
    }

    let mut tile = Brick {
        shape: Shape::Tile,
        ..Brick::new(1, 1)
    };
    for pitch in [0.0, f64::NAN, f64::INFINITY, 3e38] {
        tile.dimensions.pitch = pitch;
        rejects(tile, Error::InvalidDimensions);
    }
}

#[test]
fn checks_features_only_where_they_exist() {
    let mut part = Brick::default();
    part.dimensions.angle_degrees = 45.0;
    part.dimensions.base_size = 4.4; // Top would collapse after f32 rounding.
    rejects(part, Error::StudFit);
    for shape in [Shape::Tile, Shape::RidgeTile] {
        let mut tile = Brick { shape, ..part };
        assert!(tile.mesh().is_ok());
        tile.dimensions.pocket_base_size = 9.8;
        rejects(tile, Error::PocketFit);
        tile.dimensions.include_bottom_pockets = false;
        assert!(tile.mesh().is_ok());
    }

    let mut narrow = Brick {
        shape: Shape::InvertedSlope,
        height: Height::Quad,
        ..Brick::new(2, 1)
    };
    narrow.dimensions.stud_height = 4.0;
    assert_eq!(narrow.mesh().unwrap().pocket_count, 0);
    narrow.studs_z = 2;
    rejects(narrow, Error::PocketFit);

    narrow.shape = Shape::InvertedInnerCorner;
    narrow.studs_x = 1;
    rejects(narrow, Error::PocketFit);
    narrow.studs_z = 1;
    assert_eq!(narrow.mesh().unwrap().pocket_count, 0);

    narrow.shape = Shape::ArchBrick;
    narrow.studs_x = 2;
    assert_eq!(narrow.mesh().unwrap().pocket_count, 0);
    narrow.studs_x = 3;
    rejects(narrow, Error::PocketFit);
}

#[test]
fn round_brick_validates_profiles_even_when_no_cell_fits() {
    let mut part = Brick {
        shape: Shape::RoundBrick,
        ..Brick::new(2, 2)
    };
    part.dimensions.base_size = 10.0;
    rejects(part, Error::StudFit);
    part.dimensions.base_size = 6.8;
    part.dimensions.pocket_base_size = 10.0;
    rejects(part, Error::PocketFit);
    part.dimensions.include_bottom_pockets = false;
    assert!(part.print_mesh().is_ok());
}

#[test]
fn slope_preserves_reference_angle_and_clears_deep_pockets() {
    let mut part = Brick {
        shape: Shape::Slope,
        ..Brick::new(4, 3)
    };
    let slope = part.mesh().unwrap().slope.unwrap();
    assert!((slope.z.angle_degrees() - 25.0).abs() < 1e-10);
    assert_eq!(slope.z.run, 19.9);
    part.height = Height::Quad;
    part.dimensions.stud_height = 3.1;
    let toe = part.print_mesh().unwrap().slope.unwrap().toe;
    assert!((toe - (10.0 / 3.0 + 3.1) / 2.0).abs() < 1e-10);
    part.dimensions.stud_height = 10.0 / 3.0 - 1e-9;
    rejects(part, Error::PocketFit);
}
