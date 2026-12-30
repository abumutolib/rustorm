use rustorm::Entity;

#[derive(Entity)]
struct A {
    id: i32,
    #[row_version]
    version: Option<i32>,
}

fn main() {}
