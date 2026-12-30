use rustorm::Entity;

#[derive(Entity)]
struct A {
    id: i32,
    #[column("ID")]
    other: i32,
}

fn main() {}
