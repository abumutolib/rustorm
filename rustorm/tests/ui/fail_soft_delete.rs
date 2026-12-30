use rustorm::Entity;

#[derive(Entity)]
#[soft_delete]
struct A {
    id: i32,
}

fn main() {}
