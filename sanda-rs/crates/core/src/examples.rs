//! 처음 열었을 때 보여 주고, 새 문서의 출발점으로도 쓰는 예제들.

pub struct Example {
    pub name: &'static str,
    pub about: &'static str,
    pub script: &'static str,
}

pub const ALL: [Example; 4] = [
    Example {
        name: "카페 주문",
        about: "이어지는 절차와 동시에 도는 절차",
        script: include_str!("../../../examples/카페주문.sanda"),
    },
    Example {
        name: "로그인",
        about: "성공과 실패를 나눠서 비교",
        script: include_str!("../../../examples/로그인.sanda"),
    },
    Example {
        name: "물의 순환",
        about: "과학 수업용, 자유롭게 놓은 배치",
        script: include_str!("../../../examples/물의순환.sanda"),
    },
    Example {
        name: "입사 첫날",
        about: "한 번에 여러 곳으로 보내고 모으기",
        script: include_str!("../../../examples/입사첫날.sanda"),
    },
];

#[cfg(test)]
mod tests {
    #[test]
    fn examples_have_no_mistakes() {
        for e in super::ALL {
            let (d, diags) = crate::script::parse(e.script);
            assert!(diags.is_empty(), "{}: {diags:?}", e.name);
            assert!(d.procs.len() >= 2);
            // 예제는 정리된 모양 그대로여야 한다.
            assert_eq!(crate::script::write(&d).trim(), e.script.trim(), "{}", e.name);
        }
    }
}
