use rustorm::Entity;

#[derive(Entity)]
struct A {
    id: i32,
    #[foreign_key("users")]
    user: i32,
}

fn main() {}
