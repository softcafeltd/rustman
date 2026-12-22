#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JobKind {
    Request,
    Parse,
    Format,
    Token,
    Describe,
}

impl JobKind {
    pub(crate) const COUNT: usize = 5;

    pub(crate) const fn index(self) -> usize {
        match self {
            JobKind::Request => 0,
            JobKind::Parse => 1,
            JobKind::Format => 2,
            JobKind::Token => 3,
            JobKind::Describe => 4,
        }
    }
}
