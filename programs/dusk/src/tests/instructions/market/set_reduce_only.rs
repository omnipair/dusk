use super::*;

    #[test]
    fn the_initial_guardian_is_the_emergency_key() {
        assert_ne!(REDUCE_ONLY_EMERGENCY_AUTHORITY, Pubkey::default());
    }
