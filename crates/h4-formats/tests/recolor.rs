//! Recolouring against colours computed by the original exe (`tools/testbench/recolor.py`).
use h4_formats::recolor::Recolor;

#[test]
fn colours_match_the_exe() {
    let mut checked = 0;
    for line in include_str!("fixtures/recolor.tsv").lines().filter(|l| !l.starts_with('#')) {
        let (input, output) = line.split_once(" -> ").unwrap();
        let input: Vec<&str> = input.split(' ').collect();
        let number = |i: usize| input[i].parse::<i32>().unwrap();
        let color = [0, 1, 2].map(|i| input[i].parse::<u8>().unwrap());
        let hue = (input[3] != "-").then(|| number(3));
        let recolor = Recolor { hue, saturation: number(4), brightness: number(5) };
        let expected: Vec<u8> = output.split(' ').map(|v| v.parse().unwrap()).collect();
        assert_eq!(recolor.apply(color)[..], expected[..], "{line}");
        checked += 1;
    }
    assert_eq!(checked, 2000);
}
