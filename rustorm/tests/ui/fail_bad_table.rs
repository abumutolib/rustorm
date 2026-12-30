use rustorm::Entity;

#[derive(Entity)]
#[table("users; DROP TABLE users")]
struct A {
    id: i32,
}

fn main() {}
