use crate::Brick;
use std::io::{self, Write};

impl Brick {
    /// Writes the [print mesh](Self::print_mesh) as binary STL in millimetres, with Z up.
    ///
    /// The vertices include the brick's direction. STL carries no material or unit metadata.
    ///
    /// # Errors
    ///
    /// Invalid geometry returns [`io::ErrorKind::InvalidInput`] before any bytes are
    /// written. Errors from the writer are propagated unchanged.
    pub fn write_stl(&self, mut out: impl Write) -> io::Result<()> {
        let mesh = self
            .print_mesh()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

        // Even the largest supported footprint fits the STL triangle count.
        out.write_all(&[0; 80])?;
        out.write_all(&(mesh.triangle_count() as u32).to_le_bytes())?;

        for (i, face) in mesh.positions.chunks(3).enumerate() {
            // One face normal and three vertices rotated +90° about X.
            let vectors = [mesh.normals[3 * i], face[0], face[1], face[2]];
            let values = vectors.into_iter().flat_map(|[x, y, z]| [x, -z, y]);
            let mut record = [0; 50]; // Last two bytes are the zero attribute count.
            for (dst, value) in record[..48].chunks_mut(4).zip(values) {
                dst.copy_from_slice(&value.to_le_bytes());
            }
            out.write_all(&record)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Shape;

    #[test]
    fn stl_preserves_the_turned_print_mesh_with_z_up() {
        let brick = Brick {
            shape: Shape::Slope,
            direction: 1,
            ..Brick::new(4, 3)
        };
        let mesh = brick.print_mesh().unwrap();
        let mut bytes = Vec::new();
        brick.write_stl(&mut bytes).unwrap();

        let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
        assert_eq!(count, mesh.triangle_count());
        assert_eq!(bytes.len(), 84 + 50 * count);
        for (i, facet) in bytes[84..].chunks(50).enumerate() {
            assert_eq!(facet[48..], [0, 0]);
            let mut vectors = facet[..48].chunks(12).map(|bytes| {
                let read = |i| f32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
                [read(0), read(8), -read(4)]
            });
            assert_eq!(vectors.next(), Some(mesh.normals[3 * i]));
            assert!(vectors.eq(mesh.positions[3 * i..3 * i + 3].iter().copied()));
        }
    }

    #[test]
    fn invalid_input_writes_nothing() {
        let mut bytes = Vec::new();
        let error = Brick::new(0, 1).write_stl(&mut bytes).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(bytes.is_empty());
    }
}
