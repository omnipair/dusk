use super::*;

    #[test]
    fn any_listed_guardian_switches_guards_on_and_none_switches_them_off() {
        let listed = [Pubkey::new_unique(), Pubkey::new_unique()];
        let mut authority = FutarchyAuthority::initialize(
            Pubkey::new_unique(),
            None,
            None,
            0,
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            Pubkey::new_unique(),
            255,
            listed[0],
        )
        .unwrap();
        authority.guardians = FutarchyAuthority::guardian_slots(&listed).unwrap();
        for guardian in listed {
            let is_authority = guard_role(guardian, &authority).unwrap();
            assert!(!is_authority);
            assert!(guarded_flag(false, Some(true), is_authority));
            assert!(guarded_flag(true, Some(false), is_authority));
        }
        let is_authority = guard_role(authority.authority, &authority).unwrap();
        assert!(!guarded_flag(true, Some(false), is_authority));
        assert_eq!(guard_role(Pubkey::new_unique(), &authority), None);
    }
