//! The control keys of one kitty graphics command: `a=T,f=100,i=7,...`.

/// A parsed command. Keys that are missing keep the protocol's defaults; unknown keys are ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub action: u8,
    pub medium: u8,
    pub format: u32,
    pub compressed: bool,
    pub id: u32,
    pub number: u32,
    pub placement: u32,
    pub more: bool,
    pub quiet: u8,
    pub width: u32,
    pub height: u32,
    pub src: [u32; 4],
    pub cells: [u32; 2],
    pub offset: [u32; 2],
    pub stay: bool,
    pub delete: u8,
}

impl Default for Command {
    fn default() -> Self {
        Self {
            action: b't',
            medium: b'd',
            format: 32,
            compressed: false,
            id: 0,
            number: 0,
            placement: 0,
            more: false,
            quiet: 0,
            width: 0,
            height: 0,
            src: [0; 4],
            cells: [0; 2],
            offset: [0; 2],
            stay: false,
            delete: b'a',
        }
    }
}

impl Command {
    /// Parse `k=v,k=v`. A pair that is malformed or has a bad number is skipped.
    pub fn parse(keys: &str) -> Self {
        let mut cmd = Self::default();
        for pair in keys.split(',') {
            let Some((key, value)) = pair.split_once('=') else { continue };
            if let [k] = key.as_bytes() {
                cmd.set(*k, value);
            }
        }
        cmd
    }

    fn set(&mut self, key: u8, value: &str) {
        let letter = value.bytes().next();
        let number = value.parse::<u32>().ok();
        match (key, letter, number) {
            (b'a', Some(c), _) => self.action = c,
            (b't', Some(c), _) => self.medium = c,
            (b'o', Some(c), _) => self.compressed = c == b'z',
            (b'd', Some(c), _) => self.delete = c,
            (b'f', _, Some(n)) => self.format = n,
            (b'm', _, Some(n)) => self.more = n == 1,
            (b'q', _, Some(n)) => self.quiet = u8::try_from(n).unwrap_or(0),
            (b'C', _, Some(n)) => self.stay = n == 1,
            (_, _, Some(n)) => self.set_number(key, n),
            _ => {}
        }
    }

    fn set_number(&mut self, key: u8, n: u32) {
        match key {
            b'i' => self.id = n,
            b'I' => self.number = n,
            b'p' => self.placement = n,
            b's' => self.width = n,
            b'v' => self.height = n,
            b'x' => self.src[0] = n,
            b'y' => self.src[1] = n,
            b'w' => self.src[2] = n,
            b'h' => self.src[3] = n,
            b'c' => self.cells[0] = n,
            b'r' => self.cells[1] = n,
            b'X' => self.offset[0] = n,
            b'Y' => self.offset[1] = n,
            _ => {}
        }
    }

    /// Whether the command carries an image to store.
    pub fn transmits(&self) -> bool {
        matches!(self.action, b't' | b'T' | b'q')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let c = Command::parse("");
        assert_eq!((c.action, c.medium, c.format, c.delete), (b't', b'd', 32, b'a'));
    }

    #[test]
    fn parses_keys() {
        let c = Command::parse("a=T,f=100,o=z,i=7,I=3,p=2,m=1,q=2,s=10,v=20,x=1,y=2,w=3,h=4,c=5,r=6,X=7,Y=8,C=1,d=I,zz=9");
        assert_eq!((c.action, c.format, c.compressed), (b'T', 100, true));
        assert_eq!((c.id, c.number, c.placement), (7, 3, 2));
        assert!(c.more && c.stay);
        assert_eq!((c.quiet, c.width, c.height), (2, 10, 20));
        assert_eq!((c.src, c.cells, c.offset), ([1, 2, 3, 4], [5, 6], [7, 8]));
        assert_eq!(c.delete, b'I');
    }

    #[test]
    fn skips_bad_pairs() {
        let c = Command::parse("i=x,,=,foo,s=-1,v=5");
        assert_eq!((c.id, c.width, c.height), (0, 0, 5));
    }
}
