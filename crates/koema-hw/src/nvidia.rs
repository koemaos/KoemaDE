//! Which NVIDIA driver branch serves a card, from NVIDIA's own list (`data/nvidia.ids`, generated
//! by `scripts/gerar-tabela-nvidia.py`).

/// The driver a card of vendor `10de` gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Branch {
    /// The newest proprietary driver, with NVIDIA's open kernel modules.
    Current,
    /// The proprietary 580.xx branch, the last one for Maxwell, Pascal and Volta.
    Legacy580,
    /// The open driver: the proprietary branches for these cards (470.xx and older) have no GBM,
    /// which Koema Comp needs.
    Nouveau,
}

const TABLE: &str = include_str!("../data/nvidia.ids");

/// The branch for the PCI device id of an NVIDIA card. A card newer than the table is `Current`.
pub fn branch(device: u16) -> Branch {
    let mut entries = TABLE
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let (key, id) = line.split_once(' ')?;
            Some((key, u16::from_str_radix(id, 16).ok()?))
        });
    match entries.find(|&(key, id)| (key == "current-from" && device >= id) || (key == "580" && device == id))
    {
        Some(("current-from", _)) => Branch::Current,
        Some(_) => Branch::Legacy580,
        None => Branch::Nouveau,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_of_the_table_is_read() {
        let lines = TABLE.lines().filter(|line| !line.starts_with('#'));
        for line in lines {
            let (key, id) = line.split_once(' ').expect(line);
            assert!(matches!(key, "current-from" | "580"), "{line}");
            u16::from_str_radix(id, 16).expect(line);
        }
        assert_eq!(
            TABLE
                .lines()
                .filter(|line| line.starts_with("current-from "))
                .count(),
            1
        );
    }

    #[test]
    fn known_cards_get_their_branch() {
        assert_eq!(branch(0x2882), Branch::Current, "GeForce RTX 4060");
        assert_eq!(
            branch(0x1e02),
            Branch::Current,
            "TITAN RTX, the oldest current card"
        );
        assert_eq!(branch(0xffff), Branch::Current, "a card newer than the table");
        assert_eq!(branch(0x1c03), Branch::Legacy580, "GeForce GTX 1060 6GB");
        assert_eq!(
            branch(0x1340),
            Branch::Legacy580,
            "GeForce 830M, the lowest 580.xx id"
        );
        assert_eq!(branch(0x11c0), Branch::Nouveau, "GeForce GTX 660 (470.xx)");
        assert_eq!(branch(0x06c0), Branch::Nouveau, "GeForce GTX 480 (390.xx)");
        assert_eq!(branch(0x1dff), Branch::Nouveau, "between the lists and in none");
    }
}
