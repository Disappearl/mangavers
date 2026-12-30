//! Движок не должен требовать на чужом компьютере Visual C++: его часть вшивается внутрь.
fn main() {
    static_vcruntime::metabuild();
}
