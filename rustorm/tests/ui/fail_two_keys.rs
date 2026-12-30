use rustorm::Entity;

#[derive(Entity)]
struct A {
    #[primary_key]
    a: i32,
    #[primary_key]
    b: i32,
}

fn main() {}
