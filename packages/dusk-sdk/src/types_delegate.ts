/**
 * Program IDL in camelCase format in order to be used in JS/TS.
 *
 * Note that this is only a type helper and is not the actual IDL. The original
 * IDL can be found at `target/idl/leverage_delegate.json`.
 */
export type LeverageDelegate = {
  "address": "DeLeg2Ls6rAdG8z3tgt8u8XKJh3La96zVFX2GFYaRsim",
  "metadata": {
    "name": "leverageDelegate",
    "version": "2.1.0",
    "spec": "0.1.0",
    "description": "Permissionless leverage delegation strategies for Omnipair V2 (Dusk)"
  },
  "instructions": [
    {
      "name": "afterCloseOrder",
      "discriminator": [
        156,
        224,
        238,
        250,
        95,
        229,
        235,
        59
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  108,
                  101,
                  118,
                  101,
                  114,
                  97,
                  103,
                  101,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "order.position",
                "account": "leverageOrder"
              },
              {
                "kind": "account",
                "path": "order.owner",
                "account": "leverageOrder"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "owner",
          "writable": true
        },
        {
          "name": "leveragePosition"
        },
        {
          "name": "leverageDelegation"
        },
        {
          "name": "ownerTokenAccount"
        },
        {
          "name": "executorTokenAccount"
        },
        {
          "name": "feeRecipient"
        },
        {
          "name": "tokenMint"
        },
        {
          "name": "executor",
          "docs": [
            "across the delegated callback boundary."
          ]
        },
        {
          "name": "futarchyAuthority"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "executeOrderArgs"
            }
          }
        }
      ]
    },
    {
      "name": "beforeStopLoss",
      "discriminator": [
        246,
        62,
        82,
        232,
        168,
        199,
        121,
        78
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  108,
                  101,
                  118,
                  101,
                  114,
                  97,
                  103,
                  101,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "leveragePosition"
              },
              {
                "kind": "account",
                "path": "order.owner",
                "account": "leverageOrder"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "market"
        },
        {
          "name": "leveragePosition"
        },
        {
          "name": "leverageDelegation"
        },
        {
          "name": "ownerTokenAccount"
        },
        {
          "name": "feeRecipient"
        },
        {
          "name": "executorTokenAccount"
        },
        {
          "name": "futarchyAuthority"
        },
        {
          "name": "collateralMint",
          "docs": [
            "Used to verify the exact net reserve credit for Token-2022 collateral."
          ]
        },
        {
          "name": "tokenMint"
        },
        {
          "name": "executor",
          "docs": [
            "across the delegated callback boundary."
          ]
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "executeOrderArgs"
            }
          }
        }
      ]
    },
    {
      "name": "beforeTakeProfit",
      "discriminator": [
        5,
        35,
        111,
        0,
        223,
        131,
        193,
        31
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  108,
                  101,
                  118,
                  101,
                  114,
                  97,
                  103,
                  101,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "leveragePosition"
              },
              {
                "kind": "account",
                "path": "order.owner",
                "account": "leverageOrder"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "market"
        },
        {
          "name": "leveragePosition"
        },
        {
          "name": "leverageDelegation"
        },
        {
          "name": "ownerTokenAccount"
        },
        {
          "name": "feeRecipient"
        },
        {
          "name": "executorTokenAccount"
        },
        {
          "name": "futarchyAuthority"
        },
        {
          "name": "collateralMint",
          "docs": [
            "Used to verify the exact net reserve credit for Token-2022 collateral."
          ]
        },
        {
          "name": "tokenMint"
        },
        {
          "name": "executor",
          "docs": [
            "across the delegated callback boundary."
          ]
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "executeOrderArgs"
            }
          }
        }
      ]
    },
    {
      "name": "cancelFeeOrder",
      "discriminator": [
        229,
        70,
        34,
        140,
        64,
        127,
        187,
        236
      ],
      "accounts": [
        {
          "name": "owner",
          "writable": true,
          "signer": true,
          "relations": [
            "order"
          ]
        },
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  102,
                  101,
                  101,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "owner"
              }
            ]
          }
        },
        {
          "name": "market",
          "relations": [
            "order"
          ]
        },
        {
          "name": "baseMint"
        },
        {
          "name": "quoteMint"
        },
        {
          "name": "srlpMint"
        },
        {
          "name": "agentBaseAccount",
          "writable": true
        },
        {
          "name": "agentQuoteAccount",
          "writable": true
        },
        {
          "name": "agentSrlpAccount",
          "writable": true
        },
        {
          "name": "ownerBaseAccount",
          "writable": true
        },
        {
          "name": "ownerQuoteAccount",
          "writable": true
        },
        {
          "name": "ownerSrlpAccount",
          "writable": true
        },
        {
          "name": "ownerBaseYieldAccount",
          "writable": true
        },
        {
          "name": "ownerQuoteYieldAccount",
          "writable": true
        },
        {
          "name": "duskEventAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  95,
                  95,
                  101,
                  118,
                  101,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                191,
                215,
                212,
                251,
                99,
                56,
                173,
                153,
                111,
                148,
                21,
                75,
                3,
                218,
                23,
                103,
                79,
                180,
                128,
                81,
                2,
                39,
                161,
                28,
                97,
                171,
                128,
                186,
                27,
                5,
                63,
                183
              ]
            }
          }
        },
        {
          "name": "duskProgram",
          "address": "Duskgc8p91jVZV5h9BrUitdZmLjqSVFakoWoW4sKTjcr"
        },
        {
          "name": "tokenProgram",
          "address": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        }
      ],
      "args": []
    },
    {
      "name": "cancelHlpOrder",
      "discriminator": [
        129,
        178,
        88,
        77,
        244,
        39,
        12,
        194
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  104,
                  108,
                  112,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "order.market",
                "account": "hlpOrder"
              },
              {
                "kind": "account",
                "path": "owner"
              },
              {
                "kind": "account",
                "path": "order.target_hlp_mint",
                "account": "hlpOrder"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "targetHlpMint"
        },
        {
          "name": "custodyHlpAccount",
          "writable": true
        },
        {
          "name": "ownerHlpAccount",
          "writable": true
        },
        {
          "name": "owner",
          "signer": true
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "hlpOrderIdArgs"
            }
          }
        }
      ]
    },
    {
      "name": "cancelLeverageEntryOrder",
      "discriminator": [
        171,
        34,
        4,
        86,
        45,
        211,
        119,
        82
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  108,
                  101,
                  118,
                  101,
                  114,
                  97,
                  103,
                  101,
                  95,
                  101,
                  110,
                  116,
                  114,
                  121,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "order.market",
                "account": "leverageEntryOrder"
              },
              {
                "kind": "account",
                "path": "owner"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "debtMint",
          "writable": true
        },
        {
          "name": "fundingVault",
          "writable": true
        },
        {
          "name": "ownerFundingAccount",
          "writable": true
        },
        {
          "name": "owner",
          "writable": true,
          "signer": true
        },
        {
          "name": "tokenProgram",
          "address": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "leverageEntryOrderIdArgs"
            }
          }
        }
      ]
    },
    {
      "name": "cancelLeverageOrder",
      "discriminator": [
        26,
        88,
        173,
        106,
        175,
        242,
        203,
        122
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  108,
                  101,
                  118,
                  101,
                  114,
                  97,
                  103,
                  101,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "order.position",
                "account": "leverageOrder"
              },
              {
                "kind": "account",
                "path": "owner"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "owner",
          "writable": true,
          "signer": true
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "cancelLeverageOrderArgs"
            }
          }
        }
      ]
    },
    {
      "name": "cancelProtectionOrder",
      "discriminator": [
        46,
        254,
        83,
        54,
        193,
        197,
        151,
        138
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  116,
                  101,
                  99,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "owner"
              },
              {
                "kind": "account",
                "path": "order.order_id",
                "account": "protectionOrder"
              }
            ]
          }
        },
        {
          "name": "lpMint"
        },
        {
          "name": "custodyLpAccount",
          "writable": true
        },
        {
          "name": "ownerLpAccount",
          "writable": true
        },
        {
          "name": "owner",
          "signer": true
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        }
      ],
      "args": []
    },
    {
      "name": "closeOrphanedLeverageOrder",
      "docs": [
        "Closes an exit order whose position no longer exists, for anyone. Its",
        "rent returns to its owner."
      ],
      "discriminator": [
        176,
        122,
        17,
        153,
        186,
        82,
        169,
        244
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true
        },
        {
          "name": "owner",
          "writable": true
        },
        {
          "name": "leveragePosition",
          "docs": [
            "payouts included, and closing one returns the address to the system",
            "program."
          ]
        }
      ],
      "args": []
    },
    {
      "name": "closeProtectionOrder",
      "docs": [
        "Close a cancelled order whose LP custody is empty and whose yield",
        "accounts have nothing left to claim. Rent returns to the sponsor."
      ],
      "discriminator": [
        37,
        228,
        136,
        164,
        116,
        239,
        241,
        17
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  116,
                  101,
                  99,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "owner"
              },
              {
                "kind": "account",
                "path": "order.order_id",
                "account": "protectionOrder"
              }
            ]
          }
        },
        {
          "name": "custodyLpAccount",
          "docs": [
            "Must be empty. Cancellation refunds the whole balance, so repeating it",
            "returns a later LP transfer into custody."
          ],
          "writable": true
        },
        {
          "name": "baseYieldAccount"
        },
        {
          "name": "quoteYieldAccount"
        },
        {
          "name": "baseMint",
          "docs": [
            "Writable so Token-2022 can harvest withheld transfer fees before close."
          ],
          "writable": true
        },
        {
          "name": "quoteMint",
          "writable": true
        },
        {
          "name": "custodyBaseAccount",
          "docs": [
            "Order-owned asset custody that execution used, usually the order's ATA."
          ],
          "writable": true,
          "optional": true
        },
        {
          "name": "custodyQuoteAccount",
          "writable": true,
          "optional": true
        },
        {
          "name": "ownerBaseAccount",
          "docs": [
            "Required only when the matching custody account holds a balance."
          ],
          "writable": true,
          "optional": true
        },
        {
          "name": "ownerQuoteAccount",
          "writable": true,
          "optional": true
        },
        {
          "name": "owner",
          "writable": true,
          "signer": true
        },
        {
          "name": "tokenProgram",
          "address": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        }
      ],
      "args": []
    },
    {
      "name": "createFeeOrder",
      "docs": [
        "Current liquidation-relative health for an order's target, after interest accrual.",
        "This preview does not mutate market or position state."
      ],
      "discriminator": [
        195,
        32,
        118,
        61,
        145,
        244,
        9,
        221
      ],
      "accounts": [
        {
          "name": "owner",
          "writable": true,
          "signer": true
        },
        {
          "name": "market"
        },
        {
          "name": "baseMint"
        },
        {
          "name": "quoteMint"
        },
        {
          "name": "srlpMint"
        },
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  102,
                  101,
                  101,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "owner"
              }
            ]
          }
        },
        {
          "name": "agentBaseAccount"
        },
        {
          "name": "agentQuoteAccount"
        },
        {
          "name": "agentSrlpAccount"
        },
        {
          "name": "ownerBaseYieldAccount"
        },
        {
          "name": "ownerQuoteYieldAccount"
        },
        {
          "name": "agentBaseYieldAccount"
        },
        {
          "name": "agentQuoteYieldAccount"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "rule",
          "type": {
            "defined": {
              "name": "feeOrderRule"
            }
          }
        }
      ]
    },
    {
      "name": "createHlpOrder",
      "discriminator": [
        65,
        56,
        157,
        186,
        107,
        208,
        125,
        163
      ],
      "accounts": [
        {
          "name": "market"
        },
        {
          "name": "targetHlpMint"
        },
        {
          "name": "baseMint"
        },
        {
          "name": "quoteMint"
        },
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  104,
                  108,
                  112,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "owner"
              },
              {
                "kind": "account",
                "path": "targetHlpMint"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "ownerHlpAccount",
          "writable": true
        },
        {
          "name": "custodyHlpAccount",
          "writable": true
        },
        {
          "name": "baseYieldAccount",
          "writable": true
        },
        {
          "name": "quoteYieldAccount",
          "writable": true
        },
        {
          "name": "owner",
          "writable": true,
          "signer": true
        },
        {
          "name": "duskEventAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  95,
                  95,
                  101,
                  118,
                  101,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                191,
                215,
                212,
                251,
                99,
                56,
                173,
                153,
                111,
                148,
                21,
                75,
                3,
                218,
                23,
                103,
                79,
                180,
                128,
                81,
                2,
                39,
                161,
                28,
                97,
                171,
                128,
                186,
                27,
                5,
                63,
                183
              ]
            }
          }
        },
        {
          "name": "duskProgram",
          "address": "Duskgc8p91jVZV5h9BrUitdZmLjqSVFakoWoW4sKTjcr"
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "createHlpOrderArgs"
            }
          }
        }
      ]
    },
    {
      "name": "createLeverageEntryOrder",
      "discriminator": [
        142,
        234,
        116,
        175,
        25,
        208,
        151,
        23
      ],
      "accounts": [
        {
          "name": "market"
        },
        {
          "name": "debtMint"
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  108,
                  101,
                  118,
                  101,
                  114,
                  97,
                  103,
                  101,
                  95,
                  101,
                  110,
                  116,
                  114,
                  121,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "owner"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "ownerFundingAccount",
          "writable": true
        },
        {
          "name": "fundingVault",
          "writable": true
        },
        {
          "name": "owner",
          "writable": true,
          "signer": true
        },
        {
          "name": "tokenProgram",
          "address": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "createLeverageEntryOrderArgs"
            }
          }
        }
      ]
    },
    {
      "name": "createLeverageOrder",
      "discriminator": [
        197,
        206,
        10,
        223,
        89,
        46,
        93,
        17
      ],
      "accounts": [
        {
          "name": "market"
        },
        {
          "name": "leveragePosition"
        },
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  108,
                  101,
                  118,
                  101,
                  114,
                  97,
                  103,
                  101,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "leveragePosition"
              },
              {
                "kind": "account",
                "path": "owner"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "owner",
          "writable": true,
          "signer": true
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "createLeverageOrderArgs"
            }
          }
        }
      ]
    },
    {
      "name": "createProtectionOrder",
      "discriminator": [
        10,
        24,
        140,
        145,
        49,
        24,
        135,
        199
      ],
      "accounts": [
        {
          "name": "market"
        },
        {
          "name": "borrowPosition",
          "optional": true
        },
        {
          "name": "leveragePosition",
          "optional": true
        },
        {
          "name": "lpMint"
        },
        {
          "name": "baseMint"
        },
        {
          "name": "quoteMint"
        },
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  116,
                  101,
                  99,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "owner"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "ownerLpAccount",
          "writable": true
        },
        {
          "name": "custodyLpAccount",
          "writable": true
        },
        {
          "name": "baseYieldAccount",
          "writable": true
        },
        {
          "name": "quoteYieldAccount",
          "writable": true
        },
        {
          "name": "owner",
          "writable": true,
          "signer": true
        },
        {
          "name": "duskEventAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  95,
                  95,
                  101,
                  118,
                  101,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                191,
                215,
                212,
                251,
                99,
                56,
                173,
                153,
                111,
                148,
                21,
                75,
                3,
                218,
                23,
                103,
                79,
                180,
                128,
                81,
                2,
                39,
                161,
                28,
                97,
                171,
                128,
                186,
                27,
                5,
                63,
                183
              ]
            }
          }
        },
        {
          "name": "duskProgram",
          "address": "Duskgc8p91jVZV5h9BrUitdZmLjqSVFakoWoW4sKTjcr"
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "createProtectionOrderArgs"
            }
          }
        }
      ]
    },
    {
      "name": "executeFeeOrder",
      "discriminator": [
        158,
        33,
        72,
        141,
        95,
        179,
        144,
        248
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  102,
                  101,
                  101,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "order.owner",
                "account": "feeOrder"
              }
            ]
          }
        },
        {
          "name": "market",
          "writable": true,
          "relations": [
            "order"
          ]
        },
        {
          "name": "futarchyAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  102,
                  117,
                  116,
                  97,
                  114,
                  99,
                  104,
                  121,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                191,
                215,
                212,
                251,
                99,
                56,
                173,
                153,
                111,
                148,
                21,
                75,
                3,
                218,
                23,
                103,
                79,
                180,
                128,
                81,
                2,
                39,
                161,
                28,
                97,
                171,
                128,
                186,
                27,
                5,
                63,
                183
              ]
            }
          }
        },
        {
          "name": "baseMint"
        },
        {
          "name": "quoteMint"
        },
        {
          "name": "srlpMint",
          "writable": true
        },
        {
          "name": "baseReserveVault",
          "writable": true
        },
        {
          "name": "quoteReserveVault",
          "writable": true
        },
        {
          "name": "owner"
        },
        {
          "name": "ownerBaseAccount",
          "writable": true
        },
        {
          "name": "ownerQuoteAccount",
          "writable": true
        },
        {
          "name": "ownerSrlpAccount",
          "writable": true
        },
        {
          "name": "ownerBaseYieldAccount",
          "writable": true
        },
        {
          "name": "ownerQuoteYieldAccount",
          "writable": true
        },
        {
          "name": "agentBaseAccount",
          "writable": true
        },
        {
          "name": "agentQuoteAccount",
          "writable": true
        },
        {
          "name": "agentSrlpAccount",
          "writable": true
        },
        {
          "name": "agentBaseYieldAccount",
          "writable": true
        },
        {
          "name": "agentQuoteYieldAccount",
          "writable": true
        },
        {
          "name": "executor",
          "signer": true
        },
        {
          "name": "executorBaseAccount",
          "writable": true
        },
        {
          "name": "executorQuoteAccount",
          "writable": true
        },
        {
          "name": "treasuryBaseAccount",
          "writable": true
        },
        {
          "name": "treasuryQuoteAccount",
          "writable": true
        },
        {
          "name": "duskEventAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  95,
                  95,
                  101,
                  118,
                  101,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                191,
                215,
                212,
                251,
                99,
                56,
                173,
                153,
                111,
                148,
                21,
                75,
                3,
                218,
                23,
                103,
                79,
                180,
                128,
                81,
                2,
                39,
                161,
                28,
                97,
                171,
                128,
                186,
                27,
                5,
                63,
                183
              ]
            }
          }
        },
        {
          "name": "instructionsSysvar",
          "address": "Sysvar1nstructions1111111111111111111111111"
        },
        {
          "name": "duskProgram",
          "address": "Duskgc8p91jVZV5h9BrUitdZmLjqSVFakoWoW4sKTjcr"
        },
        {
          "name": "tokenProgram",
          "address": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "executeFeeOrderArgs"
            }
          }
        }
      ]
    },
    {
      "name": "executeHlpOrder",
      "discriminator": [
        186,
        50,
        177,
        108,
        168,
        202,
        142,
        201
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  104,
                  108,
                  112,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "order.owner",
                "account": "hlpOrder"
              },
              {
                "kind": "account",
                "path": "order.target_hlp_mint",
                "account": "hlpOrder"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "market",
          "writable": true
        },
        {
          "name": "futarchyAuthority"
        },
        {
          "name": "baseMint",
          "writable": true
        },
        {
          "name": "quoteMint",
          "writable": true
        },
        {
          "name": "srlpMint",
          "writable": true
        },
        {
          "name": "targetHlpMint",
          "writable": true
        },
        {
          "name": "baseReserveVault",
          "writable": true
        },
        {
          "name": "quoteReserveVault",
          "writable": true
        },
        {
          "name": "custodyTargetAccount",
          "writable": true
        },
        {
          "name": "custodyHlpAccount",
          "writable": true
        },
        {
          "name": "hlpSrlpAccount",
          "writable": true
        },
        {
          "name": "baseYieldAccount",
          "writable": true
        },
        {
          "name": "quoteYieldAccount",
          "writable": true
        },
        {
          "name": "ownerTargetAccount",
          "writable": true
        },
        {
          "name": "executorTargetAccount",
          "writable": true
        },
        {
          "name": "executor",
          "signer": true
        },
        {
          "name": "orderOwner",
          "writable": true
        },
        {
          "name": "duskEventAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  95,
                  95,
                  101,
                  118,
                  101,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                191,
                215,
                212,
                251,
                99,
                56,
                173,
                153,
                111,
                148,
                21,
                75,
                3,
                218,
                23,
                103,
                79,
                180,
                128,
                81,
                2,
                39,
                161,
                28,
                97,
                171,
                128,
                186,
                27,
                5,
                63,
                183
              ]
            }
          }
        },
        {
          "name": "duskProgram",
          "address": "Duskgc8p91jVZV5h9BrUitdZmLjqSVFakoWoW4sKTjcr"
        },
        {
          "name": "protocolFee",
          "accounts": [
            {
              "name": "feeRecipient",
              "writable": true
            }
          ]
        },
        {
          "name": "tokenProgram",
          "address": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "hlpOrderIdArgs"
            }
          }
        }
      ]
    },
    {
      "name": "executeLeverageEntryOrder",
      "discriminator": [
        99,
        67,
        57,
        97,
        204,
        71,
        172,
        144
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  108,
                  101,
                  118,
                  101,
                  114,
                  97,
                  103,
                  101,
                  95,
                  101,
                  110,
                  116,
                  114,
                  121,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "order.owner",
                "account": "leverageEntryOrder"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "market",
          "writable": true
        },
        {
          "name": "futarchyAuthority"
        },
        {
          "name": "owner",
          "writable": true
        },
        {
          "name": "leveragePosition",
          "writable": true
        },
        {
          "name": "debtMint",
          "writable": true
        },
        {
          "name": "collateralMint"
        },
        {
          "name": "debtReserveVault",
          "writable": true
        },
        {
          "name": "collateralReserveVault",
          "writable": true
        },
        {
          "name": "leverageCollateralVault",
          "writable": true
        },
        {
          "name": "fundingVault",
          "writable": true
        },
        {
          "name": "ownerRefundAccount",
          "writable": true
        },
        {
          "name": "executorBountyAccount",
          "writable": true
        },
        {
          "name": "referralPartner",
          "optional": true
        },
        {
          "name": "referralAccrual",
          "optional": true
        },
        {
          "name": "instructionsSysvar",
          "address": "Sysvar1nstructions1111111111111111111111111"
        },
        {
          "name": "executor",
          "writable": true,
          "signer": true
        },
        {
          "name": "duskEventAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  95,
                  95,
                  101,
                  118,
                  101,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                191,
                215,
                212,
                251,
                99,
                56,
                173,
                153,
                111,
                148,
                21,
                75,
                3,
                218,
                23,
                103,
                79,
                180,
                128,
                81,
                2,
                39,
                161,
                28,
                97,
                171,
                128,
                186,
                27,
                5,
                63,
                183
              ]
            }
          }
        },
        {
          "name": "duskProgram",
          "address": "Duskgc8p91jVZV5h9BrUitdZmLjqSVFakoWoW4sKTjcr"
        },
        {
          "name": "protocolFee",
          "accounts": [
            {
              "name": "feeRecipient",
              "writable": true
            }
          ]
        },
        {
          "name": "tokenProgram",
          "address": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        },
        {
          "name": "systemProgram",
          "address": "11111111111111111111111111111111"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "leverageEntryOrderIdArgs"
            }
          }
        }
      ]
    },
    {
      "name": "executeProtectionOrder",
      "discriminator": [
        243,
        193,
        48,
        224,
        173,
        161,
        129,
        87
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  116,
                  101,
                  99,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "order.owner",
                "account": "protectionOrder"
              },
              {
                "kind": "account",
                "path": "order.order_id",
                "account": "protectionOrder"
              }
            ]
          }
        },
        {
          "name": "market",
          "writable": true
        },
        {
          "name": "futarchyAuthority"
        },
        {
          "name": "borrowPosition",
          "writable": true,
          "optional": true
        },
        {
          "name": "leveragePosition",
          "writable": true,
          "optional": true
        },
        {
          "name": "positionOwner"
        },
        {
          "name": "baseMint"
        },
        {
          "name": "quoteMint"
        },
        {
          "name": "lpMint",
          "writable": true
        },
        {
          "name": "srlpMint",
          "writable": true
        },
        {
          "name": "baseReserveVault",
          "writable": true
        },
        {
          "name": "quoteReserveVault",
          "writable": true
        },
        {
          "name": "paymentVault",
          "docs": [
            "Native repayment reserve or collateral donation vault, validated by Dusk."
          ],
          "writable": true
        },
        {
          "name": "hlpSrlpAccount",
          "writable": true,
          "optional": true
        },
        {
          "name": "custodyLpAccount",
          "writable": true
        },
        {
          "name": "custodyBaseAccount",
          "writable": true
        },
        {
          "name": "custodyQuoteAccount",
          "writable": true
        },
        {
          "name": "baseYieldAccount",
          "writable": true
        },
        {
          "name": "quoteYieldAccount",
          "writable": true
        },
        {
          "name": "ownerBaseAccount",
          "writable": true
        },
        {
          "name": "ownerQuoteAccount",
          "writable": true
        },
        {
          "name": "keeperPaymentAccount",
          "writable": true
        },
        {
          "name": "referralPartner",
          "optional": true
        },
        {
          "name": "referralAccrual",
          "writable": true,
          "optional": true
        },
        {
          "name": "keeper",
          "writable": true,
          "signer": true
        },
        {
          "name": "duskEventAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  95,
                  95,
                  101,
                  118,
                  101,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                191,
                215,
                212,
                251,
                99,
                56,
                173,
                153,
                111,
                148,
                21,
                75,
                3,
                218,
                23,
                103,
                79,
                180,
                128,
                81,
                2,
                39,
                161,
                28,
                97,
                171,
                128,
                186,
                27,
                5,
                63,
                183
              ]
            }
          }
        },
        {
          "name": "duskProgram",
          "address": "Duskgc8p91jVZV5h9BrUitdZmLjqSVFakoWoW4sKTjcr"
        },
        {
          "name": "protocolFee",
          "accounts": [
            {
              "name": "feeRecipient",
              "writable": true
            }
          ]
        },
        {
          "name": "tokenProgram",
          "address": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "executeProtectionOrderArgs"
            }
          }
        }
      ]
    },
    {
      "name": "fundProtectionOrder",
      "discriminator": [
        140,
        244,
        120,
        40,
        137,
        166,
        89,
        178
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  112,
                  114,
                  111,
                  116,
                  101,
                  99,
                  116,
                  105,
                  111,
                  110,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "owner"
              },
              {
                "kind": "account",
                "path": "order.order_id",
                "account": "protectionOrder"
              }
            ]
          }
        },
        {
          "name": "lpMint"
        },
        {
          "name": "custodyLpAccount",
          "writable": true
        },
        {
          "name": "ownerLpAccount",
          "writable": true
        },
        {
          "name": "owner",
          "signer": true
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "fundProtectionOrderArgs"
            }
          }
        }
      ]
    },
    {
      "name": "previewProtectionOrder",
      "discriminator": [
        144,
        211,
        144,
        116,
        255,
        102,
        252,
        239
      ],
      "accounts": [
        {
          "name": "order"
        },
        {
          "name": "market"
        },
        {
          "name": "borrowPosition",
          "optional": true
        },
        {
          "name": "leveragePosition",
          "optional": true
        },
        {
          "name": "collateralMint"
        }
      ],
      "args": [],
      "returns": "u64"
    },
    {
      "name": "settleHlpOrderYield",
      "discriminator": [
        1,
        104,
        193,
        13,
        13,
        9,
        243,
        151
      ],
      "accounts": [
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  104,
                  108,
                  112,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "market"
              },
              {
                "kind": "account",
                "path": "order.owner",
                "account": "hlpOrder"
              },
              {
                "kind": "account",
                "path": "order.target_hlp_mint",
                "account": "hlpOrder"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "market",
          "writable": true
        },
        {
          "name": "futarchyAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  102,
                  117,
                  116,
                  97,
                  114,
                  99,
                  104,
                  121,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                191,
                215,
                212,
                251,
                99,
                56,
                173,
                153,
                111,
                148,
                21,
                75,
                3,
                218,
                23,
                103,
                79,
                180,
                128,
                81,
                2,
                39,
                161,
                28,
                97,
                171,
                128,
                186,
                27,
                5,
                63,
                183
              ]
            }
          }
        },
        {
          "name": "targetHlpMint"
        },
        {
          "name": "custodyHlpAccount",
          "writable": true
        },
        {
          "name": "ownerHlpAccount",
          "writable": true
        },
        {
          "name": "baseMint"
        },
        {
          "name": "quoteMint"
        },
        {
          "name": "baseReserveVault",
          "writable": true
        },
        {
          "name": "quoteReserveVault",
          "writable": true
        },
        {
          "name": "baseYieldAccount",
          "writable": true
        },
        {
          "name": "quoteYieldAccount",
          "writable": true
        },
        {
          "name": "ownerBaseAccount",
          "writable": true
        },
        {
          "name": "ownerQuoteAccount",
          "writable": true
        },
        {
          "name": "owner",
          "writable": true
        },
        {
          "name": "duskEventAuthority",
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  95,
                  95,
                  101,
                  118,
                  101,
                  110,
                  116,
                  95,
                  97,
                  117,
                  116,
                  104,
                  111,
                  114,
                  105,
                  116,
                  121
                ]
              }
            ],
            "program": {
              "kind": "const",
              "value": [
                191,
                215,
                212,
                251,
                99,
                56,
                173,
                153,
                111,
                148,
                21,
                75,
                3,
                218,
                23,
                103,
                79,
                180,
                128,
                81,
                2,
                39,
                161,
                28,
                97,
                171,
                128,
                186,
                27,
                5,
                63,
                183
              ]
            }
          }
        },
        {
          "name": "duskProgram",
          "address": "Duskgc8p91jVZV5h9BrUitdZmLjqSVFakoWoW4sKTjcr"
        },
        {
          "name": "tokenProgram",
          "address": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        },
        {
          "name": "token2022Program",
          "address": "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "hlpOrderIdArgs"
            }
          }
        }
      ]
    },
    {
      "name": "updateFeeOrder",
      "discriminator": [
        13,
        133,
        111,
        170,
        8,
        177,
        198,
        137
      ],
      "accounts": [
        {
          "name": "owner",
          "signer": true,
          "relations": [
            "order"
          ]
        },
        {
          "name": "order",
          "writable": true
        }
      ],
      "args": [
        {
          "name": "rule",
          "type": {
            "defined": {
              "name": "feeOrderRule"
            }
          }
        }
      ]
    },
    {
      "name": "updateLeverageOrder",
      "discriminator": [
        25,
        101,
        101,
        3,
        125,
        229,
        46,
        242
      ],
      "accounts": [
        {
          "name": "market"
        },
        {
          "name": "leveragePosition"
        },
        {
          "name": "order",
          "writable": true,
          "pda": {
            "seeds": [
              {
                "kind": "const",
                "value": [
                  108,
                  101,
                  118,
                  101,
                  114,
                  97,
                  103,
                  101,
                  95,
                  111,
                  114,
                  100,
                  101,
                  114
                ]
              },
              {
                "kind": "account",
                "path": "leveragePosition"
              },
              {
                "kind": "account",
                "path": "owner"
              },
              {
                "kind": "arg",
                "path": "args.order_id"
              }
            ]
          }
        },
        {
          "name": "owner",
          "writable": true,
          "signer": true
        }
      ],
      "args": [
        {
          "name": "args",
          "type": {
            "defined": {
              "name": "updateLeverageOrderArgs"
            }
          }
        }
      ]
    }
  ],
  "accounts": [
    {
      "name": "borrowPosition",
      "discriminator": [
        243,
        140,
        20,
        139,
        32,
        243,
        114,
        55
      ]
    },
    {
      "name": "feeOrder",
      "discriminator": [
        15,
        155,
        235,
        217,
        137,
        78,
        54,
        194
      ]
    },
    {
      "name": "futarchyAuthority",
      "discriminator": [
        175,
        247,
        160,
        182,
        140,
        128,
        211,
        226
      ]
    },
    {
      "name": "hlpOrder",
      "discriminator": [
        162,
        69,
        68,
        12,
        45,
        8,
        128,
        211
      ]
    },
    {
      "name": "leverageDelegation",
      "discriminator": [
        49,
        60,
        29,
        23,
        243,
        219,
        16,
        214
      ]
    },
    {
      "name": "leverageEntryOrder",
      "discriminator": [
        48,
        210,
        138,
        201,
        116,
        174,
        237,
        159
      ]
    },
    {
      "name": "leverageOrder",
      "discriminator": [
        232,
        162,
        45,
        148,
        106,
        106,
        37,
        132
      ]
    },
    {
      "name": "leveragePosition",
      "discriminator": [
        88,
        78,
        124,
        68,
        228,
        129,
        34,
        251
      ]
    },
    {
      "name": "market",
      "discriminator": [
        219,
        190,
        213,
        55,
        0,
        227,
        198,
        154
      ]
    },
    {
      "name": "protectionOrder",
      "discriminator": [
        253,
        82,
        0,
        91,
        178,
        213,
        96,
        185
      ]
    },
    {
      "name": "referralAccrual",
      "discriminator": [
        35,
        246,
        25,
        66,
        174,
        160,
        48,
        39
      ]
    },
    {
      "name": "referralPartner",
      "discriminator": [
        234,
        54,
        169,
        157,
        142,
        187,
        225,
        214
      ]
    },
    {
      "name": "yieldAccount",
      "discriminator": [
        233,
        241,
        119,
        6,
        2,
        14,
        106,
        156
      ]
    }
  ],
  "events": [
    {
      "name": "orderProtocolFeePaid",
      "discriminator": [
        250,
        40,
        26,
        245,
        44,
        108,
        250,
        250
      ]
    },
    {
      "name": "protectionExecuted",
      "discriminator": [
        226,
        54,
        23,
        80,
        253,
        91,
        190,
        175
      ]
    }
  ],
  "errors": [
    {
      "code": 6000,
      "name": "invalidOrder",
      "msg": "Invalid leverage order"
    },
    {
      "code": 6001,
      "name": "triggerNotMet",
      "msg": "Order trigger is not met"
    },
    {
      "code": 6002,
      "name": "invalidTokenAccount",
      "msg": "Invalid token account"
    },
    {
      "code": 6003,
      "name": "mathOverflow",
      "msg": "Math overflow"
    },
    {
      "code": 6004,
      "name": "approvalSerializationFailed",
      "msg": "Approval serialization failed"
    },
    {
      "code": 6005,
      "name": "invalidMarketVersion",
      "msg": "Unsupported Dusk market version"
    },
    {
      "code": 6006,
      "name": "minimumPayoutNotMet",
      "msg": "Net close payout is below the owner's minimum"
    },
    {
      "code": 6007,
      "name": "hlpCohortRetired",
      "msg": "The order's hLP cohort was retired; only cancellation remains"
    },
    {
      "code": 6008,
      "name": "minimumMarginNotMet",
      "msg": "Opened margin is below the owner's minimum"
    },
    {
      "code": 6009,
      "name": "unclaimedYield",
      "msg": "Harvest the order's swap fees before closing it"
    },
    {
      "code": 6010,
      "name": "protocolFeeEscrowInsufficient",
      "msg": "The order's protocol fee deposit does not cover the entry fee"
    },
    {
      "code": 6011,
      "name": "ownerSignatureRequired",
      "msg": "Yield in a transfer-fee asset is settled only with the order owner's signature"
    },
    {
      "code": 6012,
      "name": "positionStillOpen",
      "msg": "The order's position is still open"
    },
    {
      "code": 6013,
      "name": "hlpSettlementAccountsRequired",
      "msg": "An hLP order or hLP protection exit executes with both vaults' srLP accounts first"
    },
    {
      "code": 6014,
      "name": "invalidFeeOrder",
      "msg": "Invalid fee order settings"
    },
    {
      "code": 6015,
      "name": "feeOrderNotDue",
      "msg": "The fee order's rule does not hold now"
    },
    {
      "code": 6016,
      "name": "feeOrderPriceOutOfBand",
      "msg": "The pool price is outside the fee order's band"
    },
    {
      "code": 6017,
      "name": "feeOrderBelowMinimum",
      "msg": "The claimed fees are below the fee order's minimum"
    },
    {
      "code": 6018,
      "name": "feeOrderTransferFeeMint",
      "msg": "Fee orders do not run on transfer-fee tokens"
    },
    {
      "code": 6019,
      "name": "feeOrderNotRecipient",
      "msg": "The fee order is not its owner's yield recipient"
    },
    {
      "code": 6020,
      "name": "feeOrderCurveMovedThisSlot",
      "msg": "The pool's curve already changed in this slot"
    }
  ],
  "types": [
    {
      "name": "ammConfig",
      "docs": [
        "AMM controls. One-times peak amplification with zero widths selects the",
        "full-range CPMM branch of the same concentrated implementation."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "peakAmplificationNad",
            "type": "u64"
          },
          {
            "name": "coreHalfWidthBps",
            "type": "u16"
          },
          {
            "name": "fadeWidthBps",
            "type": "u16"
          },
          {
            "name": "centerEmaHalfLifeMs",
            "type": "u64"
          },
          {
            "name": "volatilityHalfLifeMs",
            "type": "u64"
          },
          {
            "name": "adjustmentStepNad",
            "type": "u64"
          },
          {
            "name": "volatilityShockCapNad",
            "type": "u64"
          },
          {
            "name": "volatilityCapNad",
            "type": "u64"
          },
          {
            "name": "divergenceFeeCoefficientNad",
            "type": "u64"
          },
          {
            "name": "volatilityFeeCoefficientNad",
            "type": "u64"
          },
          {
            "name": "reserved",
            "docs": [
              "Swap fees are paid in the asset a trade pays in, and the LPs' share",
              "is a claimable fee, never reserve principal."
            ],
            "type": {
              "array": [
                "u8",
                3
              ]
            }
          },
          {
            "name": "launchFeeStartBps",
            "docs": [
              "Optional launch-only base fee. The premium above `swap_fee_bps`",
              "decays from `start_time` and is zero after the configured duration."
            ],
            "type": "u16"
          },
          {
            "name": "launchFeeDurationSeconds",
            "type": "u64"
          },
          {
            "name": "launchFeeDecayMode",
            "type": "u8"
          },
          {
            "name": "launchMarketPriceStepBps",
            "docs": [
              "When all three values are zero, the launch fee follows the time",
              "schedule above. A fully nonzero tuple selects a price-milestone",
              "scheduler whose reference price is bound by the first liquidity seed.",
              "Base is the launch asset: the fee steps down as its price rises."
            ],
            "type": "u16"
          },
          {
            "name": "launchMarketNumberOfPeriods",
            "type": "u16"
          },
          {
            "name": "launchMarketReductionFactorBps",
            "type": "u16"
          },
          {
            "name": "launchRateLimitAsset",
            "docs": [
              "Optional launch buy-size limiter. The configured asset is the asset",
              "being bought, not the input asset. Each full/partial reference amount",
              "after the first adds `launch_rate_limit_increment_bps`, capped by",
              "`launch_rate_limit_max_fee_bps`."
            ],
            "type": "u8"
          },
          {
            "name": "launchRateLimitReferenceNad",
            "type": "u64"
          },
          {
            "name": "launchRateLimitIncrementBps",
            "type": "u16"
          },
          {
            "name": "launchRateLimitMaxFeeBps",
            "type": "u16"
          },
          {
            "name": "launchRateLimitDurationSeconds",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "ammState",
      "docs": [
        "Embedded mutable state for the concentrated curve, internal signals, and",
        "protected recenter liquidity."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "initialized",
            "type": "bool"
          },
          {
            "name": "concentrationRamp",
            "type": {
              "defined": {
                "name": "concentrationRamp"
              }
            }
          },
          {
            "name": "concentratedCurveCache",
            "docs": [
              "Concentrated CPMM-tail/band geometry. CPMM is represented by zero",
              "concentrated liquidity in this same cache."
            ],
            "type": {
              "defined": {
                "name": "concentratedCurveCache"
              }
            }
          },
          {
            "name": "hlpFundingBasePricingOffsetNad",
            "docs": [
              "Pricing-only translations between the ordinary ownership books and",
              "trading coordinates. Funding payments settle cash and liabilities;",
              "these non-redeemable offsets keep them outside trading principal."
            ],
            "type": "i128"
          },
          {
            "name": "hlpFundingQuotePricingOffsetNad",
            "type": "i128"
          },
          {
            "name": "centerPriceE18",
            "type": "u128"
          },
          {
            "name": "priceEmaE18",
            "type": "u128"
          },
          {
            "name": "priceEmaRemainderNad",
            "docs": [
              "Signed remainder of `price_ema_e18`, which is the nearest whole unit,",
              "in billionths of a unit within [-NAD/2, NAD/2): the EMA is",
              "`price_ema_e18 + price_ema_remainder_nad / NAD`."
            ],
            "type": "i32"
          },
          {
            "name": "lastTradePriceE18",
            "docs": [
              "Price printed by the last executed trade: the input to the AMM price EMA.",
              "It is historical by design; controller commits, ramp steps, loss rebases",
              "and bucket releases change the curve without a trade and leave it as is.",
              "Readers that need the current executable mark use the curve spot",
              "(`PreviewSide::spot_price_e18`), not this field."
            ],
            "type": "u128"
          },
          {
            "name": "lastObservationSlot",
            "type": "u64"
          },
          {
            "name": "lastAdjustmentSlot",
            "type": "u64"
          },
          {
            "name": "launchReferencePriceE18",
            "docs": [
              "Immutable launch price reference bound by the first fully-backed",
              "liquidity seed. Zero is allowed only before that seed."
            ],
            "type": "u128"
          },
          {
            "name": "launchFeeProgressOffset",
            "docs": [
              "Fee-schedule progress already completed by a bootstrap adapter before",
              "the market graduates into GAMM."
            ],
            "type": "u16"
          },
          {
            "name": "volatilityAccumulatorNad",
            "type": "u64"
          },
          {
            "name": "curveDepthPerShareNad",
            "type": "u128"
          },
          {
            "name": "protectedFloorPerShareNad",
            "docs": [
              "srLP principal floor protected from funded recenter/ramp impairment."
            ],
            "type": "u128"
          },
          {
            "name": "retentionRequiredNad",
            "docs": [
              "Fresh protected-profit target that arms retained surcharge routing.",
              "This is a principal-budget target, never a cap on trader fees."
            ],
            "type": "u128"
          },
          {
            "name": "bucketPriceAnchor",
            "docs": [
              "A retained-reserve movement awaits an integrated curve rebuild."
            ],
            "type": "bool"
          },
          {
            "name": "retentionStopNad",
            "docs": [
              "Hysteresis threshold below which retention remains armed."
            ],
            "type": "u128"
          },
          {
            "name": "retentionHardCapNad",
            "docs": [
              "Maximum protected principal one controller target may request/spend.",
              "It does not clip divergence or volatility surcharge amounts."
            ],
            "type": "u128"
          },
          {
            "name": "retainDynamicSurcharge",
            "docs": [
              "When true, dynamic surcharge is locked in the non-quoteable protected",
              "recenter bucket; when false, the identical trader charge is routed to",
              "claimable srLP fee accounting."
            ],
            "type": "bool"
          },
          {
            "name": "retentionTargetSaturated",
            "docs": [
              "The requested protection target exceeded its principal-budget cap."
            ],
            "type": "bool"
          },
          {
            "name": "retentionTargetStale",
            "docs": [
              "The protected bucket changed after the last exact forward-target solve.",
              "While stale, retention stays on until a decision point refreshes the",
              "target or executes a funded recenter."
            ],
            "type": "bool"
          },
          {
            "name": "deferredControllerTarget",
            "docs": [
              "Exact unfunded controller target retried by later real operations."
            ],
            "type": {
              "defined": {
                "name": "deferredControllerTarget"
              }
            }
          },
          {
            "name": "frozenHlpMask",
            "docs": [
              "A distressed hLP cannot be reconstructed as positive one-sided equity.",
              "Each bit freezes only that vault's share/debt hedge during swaps."
            ],
            "type": "u8"
          },
          {
            "name": "frozenBaseVaultBaseOffsetNad",
            "docs": [
              "Fixed virtual-coordinate adjustment captured when the vault freezes.",
              "It preserves the pre-freeze executable price without treating the",
              "vault's negative equity as spendable token inventory."
            ],
            "type": "i128"
          },
          {
            "name": "frozenBaseVaultQuoteOffsetNad",
            "type": "i128"
          },
          {
            "name": "frozenQuoteVaultBaseOffsetNad",
            "type": "i128"
          },
          {
            "name": "frozenQuoteVaultQuoteOffsetNad",
            "type": "i128"
          },
          {
            "name": "reserved",
            "type": {
              "array": [
                "u8",
                0
              ]
            }
          }
        ]
      }
    },
    {
      "name": "borrowPosition",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "positionId",
            "type": "pubkey"
          },
          {
            "name": "baseCollateral",
            "type": "u64"
          },
          {
            "name": "quoteCollateral",
            "type": "u64"
          },
          {
            "name": "globalHealthBaseContributionForQuoteDebt",
            "type": "u64"
          },
          {
            "name": "globalHealthQuoteContributionForBaseDebt",
            "type": "u64"
          },
          {
            "name": "globalHealthBaseValueForQuoteDebtNad",
            "docs": [
              "Debt-token value, in debt nad at the symmetric EMA price when",
              "it was recorded, of the contribution beside it. Global health counts",
              "a side's contributions at no more than their value at today's price,",
              "so a contribution capped at a lower price cannot grow past its cap",
              "when the collateral appreciates."
            ],
            "type": "u128"
          },
          {
            "name": "globalHealthQuoteValueForBaseDebtNad",
            "type": "u128"
          },
          {
            "name": "baseLiquidationCfBps",
            "type": "u16"
          },
          {
            "name": "quoteLiquidationCfBps",
            "type": "u16"
          },
          {
            "name": "liquidationCrowdingNad",
            "docs": [
              "Crowding each stored liquidation CF was issued at, per debt asset",
              "(`MarketAsset::code`): other borrowers' effective debt per unit of the",
              "pessimistic curve's debt reserve, in nad. A withdrawal re-issues the CF",
              "for the collateral that remains at no more crowding than this, so later",
              "debt or LP exits cannot freeze the position's collateral."
            ],
            "type": {
              "array": [
                "u64",
                2
              ]
            }
          },
          {
            "name": "baseReferralPartner",
            "type": "pubkey"
          },
          {
            "name": "quoteReferralPartner",
            "type": "pubkey"
          },
          {
            "name": "baseReferralInterestShareBps",
            "type": "u16"
          },
          {
            "name": "quoteReferralInterestShareBps",
            "type": "u16"
          },
          {
            "name": "fixedBaseShares",
            "type": "u128"
          },
          {
            "name": "fixedQuoteShares",
            "type": "u128"
          },
          {
            "name": "fixedBasePrincipal",
            "docs": [
              "Original base borrowed by this position that has not been repaid or written off."
            ],
            "type": "u64"
          },
          {
            "name": "fixedQuotePrincipal",
            "docs": [
              "Original quote borrowed by this position that has not been repaid or written off."
            ],
            "type": "u64"
          },
          {
            "name": "principalBasis",
            "docs": [
              "Principal and share basis immediately after the last borrow, per asset."
            ],
            "type": {
              "array": [
                "u64",
                2
              ]
            }
          },
          {
            "name": "shareBasis",
            "type": {
              "array": [
                "u128",
                2
              ]
            }
          },
          {
            "name": "referralDebtBasis",
            "type": {
              "array": [
                {
                  "defined": {
                    "name": "referralDebtBasis"
                  }
                },
                2
              ]
            }
          },
          {
            "name": "activeLiquidationSession",
            "type": "pubkey"
          },
          {
            "name": "auctionDebtAsset",
            "type": "u8"
          },
          {
            "name": "auctionStartTime",
            "type": "i64"
          },
          {
            "name": "bump",
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "cancelLeverageOrderArgs",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "orderId",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "closeApprovalQuote",
      "docs": [
        "Dusk-owned, transaction-local approval context. Written immediately before",
        "the read-only delegate callback and cleared before settlement. A standalone",
        "delegate invocation cannot authenticate an off-chain or old quote with it."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "slot",
            "type": "u64"
          },
          {
            "name": "closeBps",
            "type": "u16"
          },
          {
            "name": "collateralCredit",
            "type": "u64"
          },
          {
            "name": "selectedOutput",
            "type": "u64"
          },
          {
            "name": "payoutRoom",
            "docs": [
              "Payout lane room the close pays within, in debt-asset atoms, set",
              "before the delegate callback so Dusk and the delegate split the",
              "residual the same way. The rest is parked for the owner."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "concentratedCurveCache",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "mathRevision",
            "type": "u8"
          },
          {
            "name": "peakAmplificationNad",
            "type": "u64"
          },
          {
            "name": "coreHalfWidthBps",
            "type": "u16"
          },
          {
            "name": "fadeWidthBps",
            "type": "u16"
          },
          {
            "name": "tailLiquidity",
            "type": "u128"
          },
          {
            "name": "concentratedLiquidity",
            "type": "u128"
          },
          {
            "name": "coreLowerSqrtPriceE18",
            "docs": [
              "Band bounds on the curve's square-root price coordinate,",
              "`sqrt(price) * 1e18` floored, the price in quote per base at the",
              "market amount scale: the core's lower and upper bound, then the",
              "shoulder's."
            ],
            "type": "u128"
          },
          {
            "name": "coreUpperSqrtPriceE18",
            "type": "u128"
          },
          {
            "name": "outerLowerSqrtPriceE18",
            "type": "u128"
          },
          {
            "name": "outerUpperSqrtPriceE18",
            "type": "u128"
          }
        ]
      }
    },
    {
      "name": "concentratedCurveParameters",
      "docs": [
        "Operator configuration surface for the concentrated curve.",
        "",
        "`peak_amplification_nad` is center liquidity depth relative to a CPMM with",
        "the same center reserves. `core_half_width_bps` keeps that complete depth",
        "active around the sticky center. `fade_width_bps` adds one deterministic",
        "half-depth shoulder before the nonzero full-range CPMM tail. One-times",
        "amplification with zero widths is exact CPMM."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "peakAmplificationNad",
            "type": "u64"
          },
          {
            "name": "coreHalfWidthBps",
            "type": "u16"
          },
          {
            "name": "fadeWidthBps",
            "type": "u16"
          }
        ]
      }
    },
    {
      "name": "concentrationRamp",
      "docs": [
        "Scheduled targets do not mutate live geometry until a guarded step succeeds."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "active",
            "type": "bool"
          },
          {
            "name": "start",
            "type": {
              "defined": {
                "name": "concentratedCurveParameters"
              }
            }
          },
          {
            "name": "target",
            "type": {
              "defined": {
                "name": "concentratedCurveParameters"
              }
            }
          },
          {
            "name": "startSlot",
            "type": "u64"
          },
          {
            "name": "endSlot",
            "type": "u64"
          },
          {
            "name": "lastAttemptSlot",
            "docs": [
              "Successful or rejected steps are attempted at most once per slot."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "createHlpOrderArgs",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "orderId",
            "type": "u64"
          },
          {
            "name": "kind",
            "type": "u8"
          },
          {
            "name": "hlpAmount",
            "type": "u64"
          },
          {
            "name": "triggerNad",
            "docs": [
              "Stop Loss: principal NAV per hLP token in NAD. Stop Rate: opposite",
              "funding APR in NAD (NAD == 100% APR)."
            ],
            "type": "u64"
          },
          {
            "name": "minTargetAmountOut",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "createLeverageEntryOrderArgs",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "orderId",
            "type": "u64"
          },
          {
            "name": "positionId",
            "type": "pubkey"
          },
          {
            "name": "debtAsset",
            "type": "u8"
          },
          {
            "name": "depositAmount",
            "docs": [
              "Gross amount transferred into escrow. The order records the measured",
              "net credit so Token-2022 transfer fees cannot underfund execution."
            ],
            "type": "u64"
          },
          {
            "name": "protocolFeeDepositAmount",
            "docs": [
              "Additional gross fee funding, transferred separately so margin and bounty stay intact."
            ],
            "type": "u64"
          },
          {
            "name": "minMarginAmount",
            "type": "u64"
          },
          {
            "name": "executorBounty",
            "type": "u64"
          },
          {
            "name": "multiplierBps",
            "type": "u64"
          },
          {
            "name": "limitPriceE18",
            "docs": [
              "Conservative all-in Quote-per-Base execution limit, at Dusk's `PRICE_SCALE`."
            ],
            "type": "u128"
          },
          {
            "name": "minCollateralOut",
            "type": "u64"
          },
          {
            "name": "expiryUnixTimestamp",
            "type": "i64"
          },
          {
            "name": "referrer",
            "type": {
              "option": "pubkey"
            }
          },
          {
            "name": "minOwnerRefundOut",
            "docs": [
              "Owner-signed minimum net refund on execution. A permissionless",
              "executor can only raise it, never lower it."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "createLeverageOrderArgs",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "orderId",
            "type": "u64"
          },
          {
            "name": "kind",
            "type": "u8"
          },
          {
            "name": "triggerPriceE18",
            "docs": [
              "Symmetric EMA threshold in whole debt tokens per collateral token, at Dusk's `PRICE_SCALE`."
            ],
            "type": "u128"
          },
          {
            "name": "closeBps",
            "docs": [
              "Portion of the current position closed when triggered. `10_000` is a",
              "full close; smaller values realize one proportional slice."
            ],
            "type": "u16"
          },
          {
            "name": "minOwnerPayout",
            "docs": [
              "Positive minimum owner credit in debt-token atoms after debt and all fees."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "createProtectionOrderArgs",
      "docs": [
        "Repay borrow debt, add its opposite collateral, or repay leverage debt."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "orderId",
            "type": "u64"
          },
          {
            "name": "action",
            "type": "u8"
          },
          {
            "name": "debtAsset",
            "type": "u8"
          },
          {
            "name": "lpAmount",
            "type": "u64"
          },
          {
            "name": "maxLpPerExecution",
            "type": "u64"
          },
          {
            "name": "maxPaymentPerExecution",
            "type": "u64"
          },
          {
            "name": "triggerHealthBps",
            "type": "u64"
          },
          {
            "name": "targetHealthBps",
            "type": "u64"
          },
          {
            "name": "minPaymentPerLpNad",
            "docs": [
              "Minimum gross payment per LP smallest unit, scaled by 1e9."
            ],
            "type": "u64"
          },
          {
            "name": "keeperFeeBps",
            "type": "u16"
          },
          {
            "name": "expiresAt",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "dailyBorrowBucket",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "borrowedBucket",
            "docs": [
              "Funding hLP deposits added, net of what was repaid. The bucket permits a",
              "full burst after idle and then refills over the configured period."
            ],
            "type": "u64"
          },
          {
            "name": "lastDecaySlot",
            "type": "u64"
          },
          {
            "name": "decayRemainderMs",
            "docs": [
              "Numerator remainder from `limit * elapsed_ms / period_ms`. For a fixed",
              "absolute limit, carrying it makes refill independent of how often the",
              "bucket is checkpointed. The bps-derived absolute limit can still move",
              "when conservative market depth changes."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "debt",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "fixedBaseShares",
            "type": "u128"
          },
          {
            "name": "fixedQuoteShares",
            "type": "u128"
          },
          {
            "name": "baseBorrowIndexNad",
            "type": "u128"
          },
          {
            "name": "quoteBorrowIndexNad",
            "type": "u128"
          },
          {
            "name": "baseBorrowIndexRemainder",
            "docs": [
              "Fractional index growth carried across checkpoints. Denominator is",
              "`NAD * MS_PER_YEAR`, so frequent checkpoints cannot discard interest."
            ],
            "type": "u128"
          },
          {
            "name": "quoteBorrowIndexRemainder",
            "type": "u128"
          },
          {
            "name": "baseBorrowAprNad",
            "type": "u128"
          },
          {
            "name": "quoteBorrowAprNad",
            "type": "u128"
          },
          {
            "name": "baseBorrowAprFractionE18",
            "docs": [
              "Fractional NAD APR carried by the exponential controller (scale 1e9)."
            ],
            "type": "u64"
          },
          {
            "name": "quoteBorrowAprFractionE18",
            "type": "u64"
          },
          {
            "name": "globalHealthBaseContributionForQuoteDebt",
            "type": "u64"
          },
          {
            "name": "globalHealthQuoteContributionForBaseDebt",
            "type": "u64"
          },
          {
            "name": "globalHealthBaseValueForQuoteDebtNad",
            "docs": [
              "Sum of the positions' contribution values, in debt nad."
            ],
            "type": "u128"
          },
          {
            "name": "globalHealthQuoteValueForBaseDebtNad",
            "type": "u128"
          },
          {
            "name": "baseLastAccrualSlot",
            "type": "u64"
          },
          {
            "name": "quoteLastAccrualSlot",
            "type": "u64"
          },
          {
            "name": "fixedBasePrincipal",
            "docs": [
              "Aggregate outstanding *principal* (borrowed token amount, excluding",
              "accrued interest) backing fixed margin debt on each side. Accrued",
              "interest is `fixed_*_debt - fixed_*_principal`; tracked so interest is",
              "credited to holders instead of compounding into reserves. Principal is",
              "a raw token-atom balance and is therefore bounded by the corresponding",
              "`u64` reserve custody domain."
            ],
            "type": "u64"
          },
          {
            "name": "fixedQuotePrincipal",
            "type": "u64"
          },
          {
            "name": "isolatedBaseShares",
            "docs": [
              "Aggregate isolated leverage debt. This debt contributes to utilization",
              "and interest, but is intentionally not utilized as normal margin debt.",
              "Shares remain `u128`; raw principal remains in the token account's",
              "`u64` amount domain."
            ],
            "type": "u128"
          },
          {
            "name": "isolatedQuoteShares",
            "type": "u128"
          },
          {
            "name": "isolatedBasePrincipal",
            "type": "u64"
          },
          {
            "name": "isolatedQuotePrincipal",
            "type": "u64"
          },
          {
            "name": "leverageBaseCollateral",
            "docs": [
              "Gross collateral atoms in debt-bearing leverage positions. Counts all",
              "owners and namespaces; custody donations cannot create exposure credit."
            ],
            "type": "u64"
          },
          {
            "name": "leverageQuoteCollateral",
            "type": "u64"
          },
          {
            "name": "slotBasePrincipal",
            "docs": [
              "Each side's outstanding principal (fixed plus isolated) at the slot's",
              "first interest accrual, plus principal borrowed since. Its excess over",
              "current principal is the principal repaid within the slot, which the",
              "leverage reference takes off cash, so cash a transaction raises by",
              "repaying debt cannot raise the reference a position stores."
            ],
            "type": "u64"
          },
          {
            "name": "slotQuotePrincipal",
            "type": "u64"
          },
          {
            "name": "slotPrincipalSlot",
            "docs": [
              "Slot the slot principal was recorded at; 0 before the first accrual."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "deferredControllerTarget",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "kind",
            "docs": [
              "0 = none, 2 = center move."
            ],
            "type": "u8"
          },
          {
            "name": "centerPriceE18",
            "type": "u128"
          },
          {
            "name": "requiredNad",
            "type": "u128"
          },
          {
            "name": "evaluatedBaseReserveNad",
            "type": "u128"
          },
          {
            "name": "evaluatedQuoteReserveNad",
            "type": "u128"
          },
          {
            "name": "createdSlot",
            "type": "u64"
          },
          {
            "name": "saturated",
            "type": "bool"
          }
        ]
      }
    },
    {
      "name": "executeFeeOrderArgs",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "swapAccountCount",
            "docs": [
              "How many leading remaining accounts belong to the Dusk swap (its hLP",
              "prefix when the market has active vaults)."
            ],
            "type": "u8"
          },
          {
            "name": "oracleAccountCount",
            "docs": [
              "How many remaining accounts after those are the market's oracle",
              "accounts, which an oracle-guided market's swaps and deposits read. The",
              "rest are the srLP transfer hook's accounts."
            ],
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "executeOrderArgs",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "orderId",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "executeProtectionOrderArgs",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "lpAmount",
            "type": "u64"
          },
          {
            "name": "paymentAmount",
            "docs": [
              "Maximum gross payment taken from the keeper's own token account."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "feeOrder",
      "docs": [
        "An LP's standing rule for the swap fees their srLP earns. The order's own",
        "address is the fee agent: the LP points both of their srLP yield accounts'",
        "recipient at it. When the rule holds, a keeper has the agent claim the",
        "fees and either add them back to the pool as srLP for the LP (reinvest) or",
        "swap them into one of the market's tokens and send it to the LP (convert).",
        "The LP's srLP never leaves their wallet. Pointing the recipient back at",
        "themselves in Dusk stops the order without this program."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "action",
            "docs": [
              "`FEE_ORDER_ACTION_*`."
            ],
            "type": "u8"
          },
          {
            "name": "minClaimQuote",
            "docs": [
              "Smallest claim worth executing, valued in quote atoms at the risk EMA",
              "price."
            ],
            "type": "u64"
          },
          {
            "name": "minIntervalSlots",
            "docs": [
              "Slots that must pass between two executions."
            ],
            "type": "u64"
          },
          {
            "name": "lastExecutedSlot",
            "type": "u64"
          },
          {
            "name": "minPriceE18",
            "docs": [
              "Executions only while the risk EMA price (quote per base, 1e18 scale)",
              "is inside this band; zero leaves a side open."
            ],
            "type": "u128"
          },
          {
            "name": "maxPriceE18",
            "type": "u128"
          },
          {
            "name": "maxSpotEmaGapBps",
            "docs": [
              "The pool's latest marginal price may differ from the risk EMA price by",
              "at most this share, so a pushed pool cannot fill the order."
            ],
            "type": "u16"
          },
          {
            "name": "slippageBps",
            "docs": [
              "A swap must return at least its value at the risk EMA price less this",
              "share; a deposit must mint at least its proportional srLP less it."
            ],
            "type": "u16"
          },
          {
            "name": "keeperFeeBps",
            "docs": [
              "The executor's share of each claimed token, at most",
              "`MAX_FEE_ORDER_KEEPER_BPS`."
            ],
            "type": "u16"
          },
          {
            "name": "expiresAt",
            "docs": [
              "Unix time after which the order no longer executes; zero never expires."
            ],
            "type": "i64"
          },
          {
            "name": "bump",
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "feeOrderRule",
      "docs": [
        "The owner's rule, as created or updated."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "action",
            "type": "u8"
          },
          {
            "name": "minClaimQuote",
            "type": "u64"
          },
          {
            "name": "minIntervalSlots",
            "type": "u64"
          },
          {
            "name": "minPriceE18",
            "type": "u128"
          },
          {
            "name": "maxPriceE18",
            "type": "u128"
          },
          {
            "name": "maxSpotEmaGapBps",
            "type": "u16"
          },
          {
            "name": "slippageBps",
            "type": "u16"
          },
          {
            "name": "keeperFeeBps",
            "type": "u16"
          },
          {
            "name": "expiresAt",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "fees",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "junior",
            "type": {
              "defined": {
                "name": "trancheIncome"
              }
            }
          },
          {
            "name": "ledger",
            "type": {
              "defined": {
                "name": "interestLedger"
              }
            }
          },
          {
            "name": "swapFeeGrowthIndexQ64",
            "type": "u128"
          },
          {
            "name": "interestGrowthIndexQ64",
            "docs": [
              "Ordinary srLP interest lane. Its denominator is srLP supply less junior",
              "reserve shares and both hLP vaults' srLP."
            ],
            "type": "u128"
          },
          {
            "name": "swapFeeGrowthRemainderScaled",
            "docs": [
              "Scaled fee entitlement not yet representable by the integer growth",
              "index. The corresponding whole-token backing already sits in",
              "`swap_fee_liability`; it must never be redistributed as unallocated",
              "revenue."
            ],
            "type": "u64"
          },
          {
            "name": "interestGrowthRemainderScaled",
            "docs": [
              "Interest counterpart of `swap_fee_growth_remainder_scaled`."
            ],
            "type": "u64"
          },
          {
            "name": "swapFeeCustodyBalance",
            "docs": [
              "Claimable swap fees physically held in the reserve vault but excluded",
              "from executable cash and live reserves."
            ],
            "type": "u64"
          },
          {
            "name": "swapFeeLiability",
            "type": "u64"
          },
          {
            "name": "unallocatedSwapFeeLiability",
            "type": "u64"
          },
          {
            "name": "swapProtocolFeeLiability",
            "type": "u64"
          },
          {
            "name": "swapBuybackFeeLiability",
            "type": "u64"
          },
          {
            "name": "interestProtocolFeeLiability",
            "docs": [
              "Booked protocol interest, liquidation-fee revenue and the leftover of an",
              "emptied pool, sold through the interest auction lanes. Its atoms sit in",
              "the reserve vault outside `cash_reserve`."
            ],
            "type": "u64"
          },
          {
            "name": "interestBuybackRemainderBps",
            "type": "u16"
          },
          {
            "name": "swapBuybackRemainderBps",
            "type": "u16"
          },
          {
            "name": "hlpInterestFractionQ64",
            "docs": [
              "Public senior interest first splits between vault-held and ordinary shares, then between vaults."
            ],
            "type": "u64"
          },
          {
            "name": "baseHlpInterestFractionQ64",
            "type": "u64"
          },
          {
            "name": "interestBuybackFeeLiability",
            "type": "u64"
          },
          {
            "name": "referralInterestLiability",
            "type": "u64"
          },
          {
            "name": "feeSwapAuction",
            "type": {
              "defined": {
                "name": "protocolAuctionState"
              }
            }
          },
          {
            "name": "feeInterestAuction",
            "type": {
              "defined": {
                "name": "protocolAuctionState"
              }
            }
          },
          {
            "name": "buybackSwapAuction",
            "type": {
              "defined": {
                "name": "protocolAuctionState"
              }
            }
          },
          {
            "name": "buybackInterestAuction",
            "type": {
              "defined": {
                "name": "protocolAuctionState"
              }
            }
          }
        ]
      }
    },
    {
      "name": "fundProtectionOrderArgs",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "lpAmount",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "futarchyAuthority",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "version",
            "type": "u8"
          },
          {
            "name": "authority",
            "type": "pubkey"
          },
          {
            "name": "recipients",
            "type": {
              "defined": {
                "name": "revenueRecipients"
              }
            }
          },
          {
            "name": "revenueShare",
            "type": {
              "defined": {
                "name": "revenueShare"
              }
            }
          },
          {
            "name": "maxReferralInterestShareBps",
            "type": "u16"
          },
          {
            "name": "protocolAuctionSplit",
            "type": {
              "defined": {
                "name": "protocolAuctionSplit"
              }
            }
          },
          {
            "name": "feeAuction",
            "type": {
              "defined": {
                "name": "protocolAuctionConfig"
              }
            }
          },
          {
            "name": "buybackAuction",
            "type": {
              "defined": {
                "name": "protocolAuctionConfig"
              }
            }
          },
          {
            "name": "globalReduceOnly",
            "type": "bool"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "guardians",
            "docs": [
              "Emergency keys: each may switch reduce-only and withdrawal pauses on,",
              "never off. Members first, unused slots the default key. The futarchy",
              "authority sets the whole list and switches guards off."
            ],
            "type": {
              "defined": {
                "name": "guardians"
              }
            }
          },
          {
            "name": "outflowCapBps",
            "docs": [
              "Emergency ceiling on burst and 24-hour refill in bps. Zero clears it."
            ],
            "type": "u16"
          }
        ]
      }
    },
    {
      "name": "guardians",
      "docs": [
        "Guardian slots, members first and unused slots the default key."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "keys",
            "type": {
              "array": [
                "pubkey",
                5
              ]
            }
          }
        ]
      }
    },
    {
      "name": "hlpFundingLimit",
      "docs": [
        "Fixed-layout hLP configuration. The old daily allowance is retired.",
        "Tag 0x4851 in _padding identifies the two signed customer positions.",
        "Each bucket then stores absolute base and quote atoms and sign bits",
        "(1 = negative base, 2 = negative quote), indexed by vault target."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "maxDailyBps",
            "docs": [
              "Legacy configuration for wire compatibility. No admission effect."
            ],
            "type": "u16"
          },
          {
            "name": "base",
            "docs": [
              "Base hLP position when tagged, otherwise an unused legacy bucket."
            ],
            "type": {
              "defined": {
                "name": "dailyBorrowBucket"
              }
            }
          },
          {
            "name": "quote",
            "docs": [
              "Quote hLP position when tagged, otherwise an unused legacy bucket."
            ],
            "type": {
              "defined": {
                "name": "dailyBorrowBucket"
              }
            }
          },
          {
            "name": "risk",
            "docs": [
              "Market overrides occupy 14 previously reserved bytes. All zeroes inherit defaults."
            ],
            "type": {
              "defined": {
                "name": "operatorRiskOverrides"
              }
            }
          },
          {
            "name": "padding",
            "type": "u16"
          },
          {
            "name": "reserved",
            "docs": [
              "Pending shares and start slots, each ordered srLP, base hLP, quote hLP."
            ],
            "type": {
              "array": [
                "u64",
                6
              ]
            }
          }
        ]
      }
    },
    {
      "name": "hlpOrder",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "targetHlpMint",
            "type": "pubkey"
          },
          {
            "name": "custodyHlpAccount",
            "type": "pubkey"
          },
          {
            "name": "orderId",
            "type": "u64"
          },
          {
            "name": "kind",
            "type": "u8"
          },
          {
            "name": "status",
            "type": "u8"
          },
          {
            "name": "hlpAmount",
            "type": "u64"
          },
          {
            "name": "triggerNad",
            "type": "u64"
          },
          {
            "name": "minTargetAmountOut",
            "type": "u64"
          },
          {
            "name": "bump",
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "hlpOrderIdArgs",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "orderId",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "hlpVault",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "flashCollateralDebit",
            "docs": [
              "Collateral committed to one atomic flash recovery. Receipt supply is",
              "fixed until settlement; retail operations on other positions may run."
            ],
            "type": "u64"
          },
          {
            "name": "srlpVault",
            "type": "pubkey"
          },
          {
            "name": "srlpShares",
            "type": "u64"
          },
          {
            "name": "baseHlpLiveReserve",
            "docs": [
              "hLP-owned live reserve depth that is not backed by reserve cash or",
              "normal cash-backed debt. This is the explicit synthetic live component",
              "in `r_virtual = r_cash + r_cash_backed_debt + r_hlp_live`."
            ],
            "type": "u64"
          },
          {
            "name": "quoteHlpLiveReserve",
            "type": "u64"
          },
          {
            "name": "debtShares",
            "docs": [
              "Indexed hLP funding debt counts toward junior coverage. Only public",
              "loans and isolated leverage enter cash utilization."
            ],
            "type": "u128"
          },
          {
            "name": "debtPrincipal",
            "docs": [
              "Raw borrowed token atoms; products and indexed shares stay `u128`."
            ],
            "type": "u64"
          },
          {
            "name": "hlpSupply",
            "docs": [
              "Reconciled Token-2022 receipt supply."
            ],
            "type": "u64"
          },
          {
            "name": "forfeitedHlpSupply",
            "docs": [
              "Principal units forfeited by direct burns. These units retain their",
              "backing until the cohort closes. Only live receipts earn holder yield."
            ],
            "type": "u64"
          },
          {
            "name": "residualExposure",
            "type": "i128"
          },
          {
            "name": "baseSwapFeeGrowthIndexQ64",
            "type": "u128"
          },
          {
            "name": "baseInterestGrowthIndexQ64",
            "docs": [
              "Holder index of interest credited to this vault at accrual."
            ],
            "type": "u128"
          },
          {
            "name": "quoteSwapFeeGrowthIndexQ64",
            "type": "u128"
          },
          {
            "name": "quoteInterestGrowthIndexQ64",
            "type": "u128"
          },
          {
            "name": "baseSwapFeeCheckpointQ64",
            "type": "u128"
          },
          {
            "name": "quoteSwapFeeCheckpointQ64",
            "type": "u128"
          },
          {
            "name": "baseSwapFeeRemainderQ64",
            "docs": [
              "Aggregate sub-atom srLP swap-fee entitlement carried across hLP",
              "checkpoints. Distinct from each holder YieldAccount remainder: this",
              "layer converts vault-owned srLP growth into hLP growth without",
              "double-flooring."
            ],
            "type": "u64"
          },
          {
            "name": "quoteSwapFeeRemainderQ64",
            "type": "u64"
          },
          {
            "name": "baseSwapFeeGrowthRemainderScaled",
            "docs": [
              "Sub-index distribution carry for the second, srLP-to-hLP allocation",
              "layer. Whole-token backing represented here has already left the",
              "corresponding `unallocated_*` bucket."
            ],
            "type": "u64"
          },
          {
            "name": "baseInterestGrowthRemainderScaled",
            "type": "u64"
          },
          {
            "name": "quoteSwapFeeGrowthRemainderScaled",
            "type": "u64"
          },
          {
            "name": "quoteInterestGrowthRemainderScaled",
            "type": "u64"
          },
          {
            "name": "unallocatedBaseSwapFeeAmount",
            "type": "u64"
          },
          {
            "name": "unallocatedBaseInterestAmount",
            "type": "u64"
          },
          {
            "name": "unallocatedQuoteSwapFeeAmount",
            "type": "u64"
          },
          {
            "name": "unallocatedQuoteInterestAmount",
            "type": "u64"
          },
          {
            "name": "lastNavNad",
            "type": "u128"
          },
          {
            "name": "cachedSettlementPriceE18",
            "docs": [
              "Base price in quote at `PRICE_SCALE`, for either target asset; zero means unset."
            ],
            "type": "u128"
          },
          {
            "name": "fundingAprEmaNad",
            "docs": [
              "Smoothed APR of the opposite asset borrowed by this target-asset hLP.",
              "The fixed twelve-hour half-life gives Stop Rate orders stable semantics."
            ],
            "type": "u128"
          },
          {
            "name": "fundingAprEmaLastSlot",
            "type": "u64"
          },
          {
            "name": "heldBaseInterest",
            "docs": [
              "Public interest credited to the vault's srLP while it was frozen,",
              "net of funding netting. It stays in `credited` for the vault's",
              "creditors: a terminal close applies it to the vault's debt, and a",
              "recovery that unfreezes the vault publishes it to the holders."
            ],
            "type": "u64"
          },
          {
            "name": "heldQuoteInterest",
            "type": "u64"
          },
          {
            "name": "writeOffRecoveryExempt",
            "docs": [
              "Funding gap, in borrowed atoms, opened by an external write-off that",
              "did not rebuild this vault. It earns no swap recovery bonus; the next",
              "swap that rebuilds the vault clears it."
            ],
            "type": "u64"
          },
          {
            "name": "terminalSettled",
            "docs": [
              "Set only by a terminal settlement (native close or full flash). A vault",
              "a swap merely rounded to zero shares is not settled, so its cohort",
              "cannot be rotated away while its receipts are outstanding."
            ],
            "type": "bool"
          },
          {
            "name": "feeSlot",
            "docs": [
              "Slot of the vault's last yield checkpoint. Swap fees the vault earns",
              "in a slot wait in `unallocated_*_swap_fee_amount` until its first",
              "checkpoint in a later slot."
            ],
            "type": "u64"
          },
          {
            "name": "feeSlotSupply",
            "docs": [
              "Lowest receipt supply the vault's checkpoints saw in `fee_slot`. In",
              "that slot its srLP earns swap fees only for this many receipts."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "interestLedger",
      "docs": [
        "Per-asset interest ledger. Interest is credited to holders when it",
        "accrues; claims are paid from reserve cash.",
        "",
        "With `C = cash_reserve + flash_receivable`, `D` borrower principal,",
        "`I = public_recognized + funding_recognized`, `Q = credited`,",
        "`Pu = protocol_unpaid` and `Δ = deficit`, every instruction preserves",
        "`C + D + I + Δ = curve_reserve + Q + Pu`."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "protocolBorrowIndexQ64",
            "docs": [
              "Cumulative protocol interest per concurrently outstanding debt share."
            ],
            "type": "u128"
          },
          {
            "name": "protocolIndexFractionQ64",
            "type": "u64"
          },
          {
            "name": "publicRecognized",
            "docs": [
              "Public fixed and isolated interest outstanding (debt minus principal,",
              "clamped as in `public_unpaid_interest`) as last recognized."
            ],
            "type": "u128"
          },
          {
            "name": "fundingRecognized",
            "docs": [
              "The opposite hLP vault's indexed funding debt in this asset minus its",
              "`debt_principal` (including carried funding) as last recognized."
            ],
            "type": "u128"
          },
          {
            "name": "credited",
            "docs": [
              "Credited, unclaimed interest of every holder lane, the junior seed,",
              "both hLP holder indexes, checkpointed holder balances, the operator,",
              "and index rounding dust. Includes `operator_claimable`."
            ],
            "type": "u128"
          },
          {
            "name": "protocolUnpaid",
            "docs": [
              "Protocol share of recognized interest not yet paid or written off."
            ],
            "type": "u128"
          },
          {
            "name": "operatorClaimable",
            "docs": [
              "Current operator recipient's credited, unclaimed share."
            ],
            "type": "u128"
          },
          {
            "name": "protocolFractionQ64",
            "docs": [
              "Q64 sub-atom carries of the accrual split."
            ],
            "type": "u64"
          },
          {
            "name": "operatorFractionQ64",
            "type": "u64"
          },
          {
            "name": "protocolPending",
            "docs": [
              "Protocol share already removed from `cash_reserve`, still in the",
              "reserve vault, awaiting `book_protocol_interest`."
            ],
            "type": "u64"
          },
          {
            "name": "deficit",
            "docs": [
              "Pool loss that LP capital could not absorb: the amount by which",
              "credited interest and the protocol's unpaid share exceed everything",
              "the pool holds or is owed. `curve_reserve` is zero while it is",
              "nonzero. Credited claims are not reduced; they are paid from cash as",
              "it allows. It never decreases."
            ],
            "type": "u128"
          }
        ]
      }
    },
    {
      "name": "juniorExitConfig",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "minimumNoticeSlots",
            "type": "u64"
          },
          {
            "name": "maximumNoticeSlots",
            "type": "u64"
          },
          {
            "name": "exerciseWindowSlots",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "leverageDelegation",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "position",
            "type": "pubkey"
          },
          {
            "name": "debtAsset",
            "type": "u8"
          },
          {
            "name": "delegatedProgram",
            "type": "pubkey"
          },
          {
            "name": "approvedActions",
            "type": "u32"
          },
          {
            "name": "openCurveRevision",
            "type": "u64"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "grantGeneration",
            "docs": [
              "Position grant generation at owner authorization."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "leverageEntryOrder",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "position",
            "type": "pubkey"
          },
          {
            "name": "positionId",
            "type": "pubkey"
          },
          {
            "name": "debtMint",
            "type": "pubkey"
          },
          {
            "name": "collateralMint",
            "type": "pubkey"
          },
          {
            "name": "orderId",
            "type": "u64"
          },
          {
            "name": "debtAsset",
            "type": "u8"
          },
          {
            "name": "depositCredit",
            "docs": [
              "Measured vault credit of `deposit_amount`, which funds the margin and",
              "the executor's gross bounty. The protocol fee deposit is not included."
            ],
            "type": "u64"
          },
          {
            "name": "marginAmount",
            "docs": [
              "Gross vault debit forwarded to Dusk as margin at the creation epoch's",
              "transfer fee. Execution forwards less when a later fee increase raises",
              "the bounty's gross debit."
            ],
            "type": "u64"
          },
          {
            "name": "minMarginAmount",
            "docs": [
              "Minimum margin Dusk must record for the opened position, after every",
              "transfer fee."
            ],
            "type": "u64"
          },
          {
            "name": "executorBounty",
            "docs": [
              "Minimum net credit paid to the successful executor."
            ],
            "type": "u64"
          },
          {
            "name": "multiplierBps",
            "type": "u64"
          },
          {
            "name": "limitPriceE18",
            "type": "u128"
          },
          {
            "name": "minCollateralOut",
            "type": "u64"
          },
          {
            "name": "expiryUnixTimestamp",
            "type": "i64"
          },
          {
            "name": "referrer",
            "type": {
              "option": "pubkey"
            }
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "minOwnerRefundOut",
            "docs": [
              "Owner-signed minimum net refund enforced on permissionless execution."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "leverageEntryOrderIdArgs",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "orderId",
            "type": "u64"
          },
          {
            "name": "minOwnerRefundOut",
            "docs": [
              "Minimum amount actually credited to the owner. On cancel this is the",
              "owner's bound; zero keeps cancellation available when transfer fees",
              "consume escrow. On execution it can only tighten the minimum stored",
              "at creation."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "leverageMarginTerms",
      "docs": [
        "Entry terms are snapshotted in collateral units. Price, LP activity and",
        "another trader's position cannot passively rebase an existing position."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "referenceCollateral",
            "docs": [
              "Collateral depth the maintenance tiers are sized against. Lifecycle:",
              "set from the current reference depth at opening, and again when a fully",
              "repaid position borrows again; every later size increase lowers it to",
              "min(stored, current depth), so growth can only move the position into",
              "higher-rate tiers; decreases, margin changes and price moves never",
              "change it, so shrinking cannot buy back a larger reference."
            ],
            "type": "u64"
          },
          {
            "name": "maintenanceBoundariesBps",
            "type": {
              "array": [
                "u16",
                2
              ]
            }
          },
          {
            "name": "maintenanceRatesBps",
            "type": {
              "array": [
                "u16",
                3
              ]
            }
          },
          {
            "name": "entryBufferBps",
            "type": "u16"
          },
          {
            "name": "admissionEquityCollateralNad",
            "docs": [
              "Collateral atoms times NAD, not a fixed debt-token or dollar amount.",
              "Retained on equity extraction; released proportionally on size reduction."
            ],
            "type": "u128"
          }
        ]
      }
    },
    {
      "name": "leverageOrder",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "position",
            "type": "pubkey"
          },
          {
            "name": "openCurveRevision",
            "type": "u64"
          },
          {
            "name": "orderId",
            "type": "u64"
          },
          {
            "name": "kind",
            "type": "u8"
          },
          {
            "name": "triggerPriceE18",
            "docs": [
              "Symmetric EMA threshold in whole debt tokens per collateral token, at Dusk's `PRICE_SCALE`."
            ],
            "type": "u128"
          },
          {
            "name": "closeBps",
            "type": "u16"
          },
          {
            "name": "minOwnerPayout",
            "docs": [
              "Minimum owner credit in debt-token atoms. Zero marks an order awaiting",
              "owner reauthorization. This occupies the former staged margin field."
            ],
            "type": "u64"
          },
          {
            "name": "stagedCollateralAmount",
            "type": "u64"
          },
          {
            "name": "stagedRemainingCollateralAmount",
            "type": "u64"
          },
          {
            "name": "stagedRemainingDebtShares",
            "type": "u128"
          },
          {
            "name": "stagedRemainingDebtPrincipal",
            "type": "u128"
          },
          {
            "name": "stagedOwnerTokenAccount",
            "type": "pubkey"
          },
          {
            "name": "stagedOwnerBalance",
            "type": "u64"
          },
          {
            "name": "stagedFeeRecipient",
            "type": "pubkey"
          },
          {
            "name": "stagedFeeBalance",
            "type": "u64"
          },
          {
            "name": "stagedExecutorTokenAccount",
            "type": "pubkey"
          },
          {
            "name": "stagedExecutorBalance",
            "type": "u64"
          },
          {
            "name": "stagedOutputMint",
            "type": "pubkey"
          },
          {
            "name": "stagedOutputAmount",
            "type": "u64"
          },
          {
            "name": "stagedProtocolFeeDebit",
            "type": "u64"
          },
          {
            "name": "stagedProtocolFeeCredit",
            "type": "u64"
          },
          {
            "name": "stagedExecutorCredit",
            "type": "u64"
          },
          {
            "name": "stagedExecutionValue",
            "docs": [
              "Executed collateral-sale value in debt tokens, before debt repayment."
            ],
            "type": "u64"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "grantGeneration",
            "docs": [
              "Position grant generation signed by the owner."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "leveragePosition",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "namespaceAuthority",
            "docs": [
              "Funding signer that established this position. Ordinary opens use the",
              "owner; sponsored entry orders use their owner-created order PDA."
            ],
            "type": "pubkey"
          },
          {
            "name": "positionId",
            "type": "pubkey"
          },
          {
            "name": "referralPartner",
            "type": "pubkey"
          },
          {
            "name": "referralInterestShareBps",
            "type": "u16"
          },
          {
            "name": "debtAsset",
            "type": "u8"
          },
          {
            "name": "collateralAmount",
            "type": "u64"
          },
          {
            "name": "parkedPayout",
            "docs": [
              "Debt-asset atoms a close or decrease realized for the owner that the",
              "outflow breaker could not pay at once. The owner withdraws them with",
              "`withdraw_parked_payout`; the account stays open until they are paid.",
              "Not collateral: never counted in health and never seized."
            ],
            "type": "u64"
          },
          {
            "name": "marginTerms",
            "type": {
              "defined": {
                "name": "leverageMarginTerms"
              }
            }
          },
          {
            "name": "marginAmount",
            "docs": [
              "Entry equity valued in debt-token atoms, for the collateral still held.",
              "Every collateral debit (decrease, partial close or partial liquidation)",
              "releases the debited share in proportion to collateral; an increase",
              "adds its committed margin."
            ],
            "type": "u64"
          },
          {
            "name": "openNotional",
            "docs": [
              "Entry notional for the collateral still held, maintained like",
              "`margin_amount`; an increase adds its borrowed amount plus margin."
            ],
            "type": "u64"
          },
          {
            "name": "debtPrincipal",
            "type": "u128"
          },
          {
            "name": "debtShares",
            "type": "u128"
          },
          {
            "name": "multiplierBps",
            "type": "u64"
          },
          {
            "name": "openedAt",
            "type": "i64"
          },
          {
            "name": "openedSlot",
            "type": "u64"
          },
          {
            "name": "openCurveRevision",
            "docs": [
              "Market curve revision committed by this opening. A recreated PDA gets",
              "a new revision even if it reopens in the same slot."
            ],
            "type": "u64"
          },
          {
            "name": "grantGeneration",
            "docs": [
              "Owner grant counter for this position incarnation."
            ],
            "type": "u64"
          },
          {
            "name": "referralDebtBasis",
            "type": {
              "defined": {
                "name": "referralDebtBasis"
              }
            }
          },
          {
            "name": "activeLiquidationSession",
            "type": "pubkey"
          },
          {
            "name": "closeApproval",
            "type": {
              "defined": {
                "name": "closeApprovalQuote"
              }
            }
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "marginRemainderQ64",
            "docs": [
              "Fractional opening basis retained across proportional collateral debits."
            ],
            "type": "u64"
          },
          {
            "name": "notionalRemainderQ64",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "market",
      "docs": [
        "Token amounts stored in reserves, positions, and shares are raw atoms.",
        "Internal curve quantities, risk depths, hLP NAV/exposure, and normalized",
        "debt/collateral values use `max(MIN_AMOUNT_DECIMALS, base_side.asset_decimals,",
        "quote_side.asset_decimals)` decimal places, twelve or more, including",
        "quantity fields with the historical `_nad` suffix. Prices (`*_e18`) are",
        "`u128` at `PRICE_SCALE`; rates and per-share ratios retain nine-decimal",
        "NAD scaling. The quantity scale is immutable per market."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "oracle",
            "type": {
              "defined": {
                "name": "oracleState"
              }
            }
          },
          {
            "name": "version",
            "type": "u8"
          },
          {
            "name": "srlpMint",
            "type": "pubkey"
          },
          {
            "name": "baseSide",
            "type": {
              "defined": {
                "name": "marketSide"
              }
            }
          },
          {
            "name": "quoteSide",
            "type": {
              "defined": {
                "name": "marketSide"
              }
            }
          },
          {
            "name": "config",
            "type": {
              "defined": {
                "name": "marketConfig"
              }
            }
          },
          {
            "name": "amm",
            "type": {
              "defined": {
                "name": "ammState"
              }
            }
          },
          {
            "name": "debt",
            "type": {
              "defined": {
                "name": "debt"
              }
            }
          },
          {
            "name": "tranches",
            "docs": [
              "One shared junior capital budget across both reserve/debt books."
            ],
            "type": {
              "defined": {
                "name": "trancheCapital"
              }
            }
          },
          {
            "name": "juniorExitConfig",
            "type": {
              "defined": {
                "name": "juniorExitConfig"
              }
            }
          },
          {
            "name": "tranchePolicy",
            "type": {
              "defined": {
                "name": "tranchePolicy"
              }
            }
          },
          {
            "name": "juniorMint",
            "type": "pubkey"
          },
          {
            "name": "baseHlpVault",
            "type": {
              "defined": {
                "name": "hlpVault"
              }
            }
          },
          {
            "name": "quoteHlpVault",
            "type": {
              "defined": {
                "name": "hlpVault"
              }
            }
          },
          {
            "name": "risk",
            "type": {
              "defined": {
                "name": "risk"
              }
            }
          },
          {
            "name": "paramsHash",
            "type": {
              "array": [
                "u8",
                32
              ]
            }
          },
          {
            "name": "initialLiquidityAuthority",
            "docs": [
              "One-shot signer allowed to provide the first fully-backed Base/Quote",
              "seed. It is cleared permanently once srLP supply becomes nonzero."
            ],
            "type": "pubkey"
          },
          {
            "name": "operator",
            "docs": [
              "Sole per-market authority; token ownership carries no configuration rights."
            ],
            "type": {
              "defined": {
                "name": "operatorState"
              }
            }
          },
          {
            "name": "protocolInterestMarkupBps",
            "docs": [
              "Internal mirror of the global FutarchyAuthority markup, never an operator parameter."
            ],
            "type": "u16"
          },
          {
            "name": "parameterRevisions",
            "docs": [
              "Independent monotone revisions for fee, concentration, IRM, EMA,",
              "daily-borrow-limit, center-controller, and tranche parameter families."
            ],
            "type": {
              "array": [
                "u64",
                7
              ]
            }
          },
          {
            "name": "lastMarginalObservationE18",
            "docs": [
              "Latest trader-visible marginal price committed by a curve mutation."
            ],
            "type": "u128"
          },
          {
            "name": "curveRevision",
            "docs": [
              "Monotone revision for executable-curve mutations."
            ],
            "type": "u64"
          },
          {
            "name": "riskRevision",
            "docs": [
              "Curve revision represented by the materialized lending-risk snapshot."
            ],
            "type": "u64"
          },
          {
            "name": "lastUpdateSlot",
            "type": "u64"
          },
          {
            "name": "reduceOnly",
            "type": "bool"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "outflow",
            "docs": [
              "Outflow circuit breaker (see `state/outflow.rs`)."
            ],
            "type": {
              "defined": {
                "name": "outflowState"
              }
            }
          },
          {
            "name": "hlpFundingLimit",
            "docs": [
              "Daily limit on the funding hLP deposits add. It and the field after it",
              "end the account, so every earlier field keeps its offset;",
              "`extend_market` appends both to a market created before them."
            ],
            "type": {
              "defined": {
                "name": "hlpFundingLimit"
              }
            }
          },
          {
            "name": "oracleCeilingLoss",
            "docs": [
              "Recognized oracle tail that losses took from the ceiling, held at",
              "`oracle.recognized_ordinary_supply` as the ceiling is. A depth refill",
              "step gives the ceiling back at most this much, so the ceiling never",
              "ends above its level before the losses. After `hlp_funding_limit`;",
              "`extend_market` appends both, this one at zero."
            ],
            "type": "u128"
          }
        ]
      }
    },
    {
      "name": "marketConfig",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "swapFeeBps",
            "type": "u16"
          },
          {
            "name": "divergenceFeeShareCapBps",
            "type": "u16"
          },
          {
            "name": "volatilityFeeShareCapBps",
            "type": "u16"
          },
          {
            "name": "targetHlpLeverageBps",
            "type": "u16"
          },
          {
            "name": "settlementDivergenceBps",
            "type": "u16"
          },
          {
            "name": "emaHalfLifeMs",
            "type": "u64"
          },
          {
            "name": "directionalEmaHalfLifeMs",
            "type": "u64"
          },
          {
            "name": "curveDepthEmaHalfLifeMs",
            "type": "u64"
          },
          {
            "name": "reserved",
            "type": {
              "array": [
                "u8",
                2
              ]
            }
          },
          {
            "name": "globalHealthContributionCapBps",
            "type": "u16"
          },
          {
            "name": "amm",
            "type": {
              "defined": {
                "name": "ammConfig"
              }
            }
          },
          {
            "name": "irm",
            "type": {
              "defined": {
                "name": "riskRateConfig"
              }
            }
          },
          {
            "name": "startTime",
            "type": "i64"
          }
        ]
      }
    },
    {
      "name": "marketSide",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "assetMint",
            "type": "pubkey"
          },
          {
            "name": "assetDecimals",
            "type": "u8"
          },
          {
            "name": "hlpMint",
            "type": "pubkey"
          },
          {
            "name": "reserveVault",
            "type": "pubkey"
          },
          {
            "name": "collateralVault",
            "type": "pubkey"
          },
          {
            "name": "reserves",
            "type": {
              "defined": {
                "name": "reserves"
              }
            }
          },
          {
            "name": "shares",
            "type": {
              "defined": {
                "name": "reserveShares"
              }
            }
          },
          {
            "name": "fees",
            "type": {
              "defined": {
                "name": "fees"
              }
            }
          },
          {
            "name": "reserved",
            "type": {
              "array": [
                "u64",
                3
              ]
            }
          }
        ]
      }
    },
    {
      "name": "operatorRiskOverrides",
      "docs": [
        "Fixed-width market policy. A zero field inherits its protocol default.",
        "The hLP percentage is separate because it allows an explicit zero."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "outflowCapBps",
            "type": "u16"
          },
          {
            "name": "outflowRefillHours",
            "type": "u16"
          },
          {
            "name": "floorRiseHours",
            "type": "u16"
          },
          {
            "name": "floorFallHours",
            "type": "u16"
          },
          {
            "name": "warmupHours",
            "type": "u16"
          },
          {
            "name": "laneShareBps",
            "type": "u16"
          },
          {
            "name": "hlpRefillHours",
            "type": "u16"
          }
        ]
      }
    },
    {
      "name": "operatorState",
      "docs": [
        "Operator authority is independent from LP ownership. A governance program",
        "can hold it using a signer PDA; voting and token issuance belong outside Dusk."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "authority",
            "type": "pubkey"
          },
          {
            "name": "manager",
            "docs": [
              "Optional parameter delegate; operator ownership and revenue stay with authority."
            ],
            "type": "pubkey"
          },
          {
            "name": "epoch",
            "type": "u64"
          },
          {
            "name": "revenueEpoch",
            "type": "u64"
          },
          {
            "name": "nextNonce",
            "docs": [
              "The owner's announcement nonce. Monotone across authority transfers; a",
              "closed proposal PDA cannot be reused."
            ],
            "type": "u64"
          },
          {
            "name": "pending",
            "type": "pubkey"
          },
          {
            "name": "pendingAuthor",
            "docs": [
              "Prevents a manager from replacing an operator-authored bundle."
            ],
            "type": "pubkey"
          },
          {
            "name": "revenueRecipient",
            "type": "pubkey"
          },
          {
            "name": "interestShareBps",
            "type": "u16"
          },
          {
            "name": "nextManagerNonce",
            "docs": [
              "The manager's announcement counter; its nonces are",
              "`MANAGER_NONCE_FLAG | next_manager_nonce`. Also monotone across",
              "authority and manager changes."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "oracleObservation",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "priceE18",
            "type": "u128"
          },
          {
            "name": "confidenceE18",
            "type": "u128"
          },
          {
            "name": "publishTime",
            "type": "i64"
          },
          {
            "name": "postedSlot",
            "type": "u64"
          },
          {
            "name": "sequence",
            "type": "u64"
          },
          {
            "name": "hash",
            "type": {
              "array": [
                "u8",
                32
              ]
            }
          },
          {
            "name": "sourceTimes",
            "type": {
              "array": [
                "i64",
                2
              ]
            }
          },
          {
            "name": "sourceSlots",
            "type": {
              "array": [
                "u64",
                2
              ]
            }
          },
          {
            "name": "sourceSequences",
            "docs": [
              "Independent counters retain replay protection when only one leg updates."
            ],
            "type": {
              "array": [
                "u64",
                2
              ]
            }
          },
          {
            "name": "sourceHashes",
            "docs": [
              "Each normalized report is immutable at an already observed counter."
            ],
            "type": {
              "array": [
                {
                  "array": [
                    "u8",
                    32
                  ]
                },
                2
              ]
            }
          }
        ]
      }
    },
    {
      "name": "oraclePolicy",
      "docs": [
        "Creation selects an optional policy atomically; omission uses native pricing.",
        "The policy, provider and feed identity are immutable after creation."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "format",
            "type": "u8"
          },
          {
            "name": "provider",
            "type": "pubkey"
          },
          {
            "name": "baseAccount",
            "type": "pubkey"
          },
          {
            "name": "quoteAccount",
            "type": "pubkey"
          },
          {
            "name": "baseFeedId",
            "type": {
              "array": [
                "u8",
                32
              ]
            }
          },
          {
            "name": "quoteFeedId",
            "type": {
              "array": [
                "u8",
                32
              ]
            }
          },
          {
            "name": "lambdaBps",
            "type": "u16"
          },
          {
            "name": "adjustmentCapNad",
            "type": "u64"
          },
          {
            "name": "maxAgeSeconds",
            "type": "u32"
          },
          {
            "name": "maxAgeSlots",
            "type": "u64"
          },
          {
            "name": "maxConfidenceBps",
            "type": "u16"
          },
          {
            "name": "maxPublishSkewSeconds",
            "type": "u32"
          }
        ]
      }
    },
    {
      "name": "oracleState",
      "docs": [
        "Persisted policy and replay protection. `runtime` occupies zero wire bytes",
        "and is reset on every account deserialization, including a second CPI."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "policy",
            "type": {
              "defined": {
                "name": "oraclePolicy"
              }
            }
          },
          {
            "name": "lastObservation",
            "type": {
              "defined": {
                "name": "oracleObservation"
              }
            }
          },
          {
            "name": "revision",
            "type": "u64"
          },
          {
            "name": "recognizedTailLiquidity",
            "docs": [
              "Recognized native-tail depth cannot grow merely because an OP trade",
              "moves to a different native invariant. Real ordinary LP capital scales",
              "the ceiling through its share supply; losses reduce it immediately."
            ],
            "type": "u128"
          },
          {
            "name": "recognizedOrdinarySupply",
            "type": "u64"
          },
          {
            "name": "runtime",
            "type": {
              "defined": {
                "name": "runtimePricing"
              }
            }
          }
        ]
      }
    },
    {
      "name": "orderProtocolFeePaid",
      "docs": [
        "Protocol fee charged on one order execution. `value` is the execution",
        "value the fee is assessed on. `debit` is the gross amount spent, capped by",
        "the order's fee budget; `credited` is what the treasury received after any",
        "transfer fee, and `fee` equals `credited`."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "order",
            "type": "pubkey"
          },
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "mint",
            "type": "pubkey"
          },
          {
            "name": "value",
            "type": "u64"
          },
          {
            "name": "fee",
            "type": "u64"
          },
          {
            "name": "debit",
            "type": "u64"
          },
          {
            "name": "credited",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "outflowMeter",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "levelNad",
            "docs": [
              "Used capacity in billionths of a raw token atom: raised by every metered",
              "outflow, lowered only by the linear refill, never by an inflow."
            ],
            "type": "u128"
          },
          {
            "name": "floorNad",
            "docs": [
              "Pessimistic balance of the vaults this meter watches, in billionths of",
              "a raw token atom."
            ],
            "type": "u128"
          },
          {
            "name": "floorInitSlot",
            "docs": [
              "One plus the slot at which the floor was first set; zero while unset."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "outflowSide",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "meters",
            "docs": [
              "`[cash, custody]`."
            ],
            "type": {
              "array": [
                {
                  "defined": {
                    "name": "outflowMeter"
                  }
                },
                2
              ]
            }
          },
          {
            "name": "observed",
            "docs": [
              "Balances of `[reserve, collateral, leverage]` vaults at the end of the",
              "last metered instruction that included each."
            ],
            "type": {
              "array": [
                "u64",
                3
              ]
            }
          },
          {
            "name": "leverageVault",
            "docs": [
              "Canonical leverage collateral vault, `[\"leverage_collateral\", market,",
              "mint]`, fixed at market creation. The other two keys live in",
              "`MarketSide`."
            ],
            "type": "pubkey"
          },
          {
            "name": "operatorCap",
            "docs": [
              "Operator's absolute burst cap in raw atoms; zero means none. The",
              "effective cap of each meter is the smaller of this and the share cap."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "outflowState",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "withdrawalsPaused",
            "docs": [
              "Guardian or futarchy pause: every metered outflow that adds risk or",
              "removes assets reverts, and so does every hLP rescue; liquidations and",
              "swaps keep running."
            ],
            "type": "bool"
          },
          {
            "name": "capBps",
            "docs": [
              "Mirror of `FutarchyAuthority::outflow_cap_bps`."
            ],
            "type": "u16"
          },
          {
            "name": "lastSlot",
            "type": "u64"
          },
          {
            "name": "sides",
            "docs": [
              "`[base, quote]`."
            ],
            "type": {
              "array": [
                {
                  "defined": {
                    "name": "outflowSide"
                  }
                },
                2
              ]
            }
          }
        ]
      }
    },
    {
      "name": "protectionExecuted",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "order",
            "type": "pubkey"
          },
          {
            "name": "position",
            "type": "pubkey"
          },
          {
            "name": "keeper",
            "type": "pubkey"
          },
          {
            "name": "lpBurned",
            "type": "u64"
          },
          {
            "name": "payment",
            "type": "u64"
          },
          {
            "name": "reward",
            "type": "u64"
          },
          {
            "name": "healthBeforeBps",
            "type": "u64"
          },
          {
            "name": "healthAfterBps",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "protectionOrder",
      "docs": [
        "A prepaid, recurring authorization. Future debt on this position is covered",
        "until expiry or cancellation, subject to the remaining LP budget."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "position",
            "type": "pubkey"
          },
          {
            "name": "positionOwner",
            "type": "pubkey"
          },
          {
            "name": "lpMint",
            "type": "pubkey"
          },
          {
            "name": "custodyLpAccount",
            "type": "pubkey"
          },
          {
            "name": "orderId",
            "type": "u64"
          },
          {
            "name": "action",
            "docs": [
              "0: borrow repayment; 1: borrow collateral donation; 2: leverage repayment."
            ],
            "type": "u8"
          },
          {
            "name": "debtAsset",
            "type": "u8"
          },
          {
            "name": "active",
            "type": "bool"
          },
          {
            "name": "remainingLp",
            "type": "u64"
          },
          {
            "name": "maxLpPerExecution",
            "type": "u64"
          },
          {
            "name": "maxPaymentPerExecution",
            "type": "u64"
          },
          {
            "name": "triggerHealthBps",
            "type": "u64"
          },
          {
            "name": "targetHealthBps",
            "type": "u64"
          },
          {
            "name": "minPaymentPerLpNad",
            "docs": [
              "Minimum gross payment per LP smallest unit, scaled by 1e9."
            ],
            "type": "u64"
          },
          {
            "name": "keeperFeeBps",
            "type": "u16"
          },
          {
            "name": "expiresAt",
            "type": "i64"
          },
          {
            "name": "bump",
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "protocolAuctionConfig",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "acceptedMint",
            "docs": [
              "Default payment mint for newly configured curves. Each curve stores its",
              "own mint; changing this default never reinterprets existing reserves."
            ],
            "type": "pubkey"
          },
          {
            "name": "recipients",
            "type": {
              "defined": {
                "name": "protocolAuctionRecipients"
              }
            }
          }
        ]
      }
    },
    {
      "name": "protocolAuctionRecipients",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "treasury",
            "type": "pubkey"
          },
          {
            "name": "stakingVault",
            "type": "pubkey"
          },
          {
            "name": "treasuryBps",
            "type": "u16"
          },
          {
            "name": "stakingVaultBps",
            "type": "u16"
          }
        ]
      }
    },
    {
      "name": "protocolAuctionSplit",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "feeAuctionBps",
            "type": "u16"
          },
          {
            "name": "buybackAuctionBps",
            "type": "u16"
          }
        ]
      }
    },
    {
      "name": "protocolAuctionState",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "acceptedMint",
            "docs": [
              "A configured curve binds raw payment reserves to this specific mint."
            ],
            "type": "pubkey"
          },
          {
            "name": "virtualSoldReserve",
            "type": "u128"
          },
          {
            "name": "virtualPaymentReserve",
            "type": "u128"
          },
          {
            "name": "soldRatePerDay",
            "type": "u64"
          },
          {
            "name": "lastUpdateSlot",
            "docs": [
              "Initialized by governance, then advanced only by successful settlements.",
              "Fee arrivals and exhaustion of actual inventory never restart this clock."
            ],
            "type": "u64"
          },
          {
            "name": "streamRemainder",
            "docs": [
              "Fractional streamed atoms, with a denominator of nominal slots per day."
            ],
            "type": "u64"
          },
          {
            "name": "stakingRemainderBps",
            "docs": [
              "Fractional staking-vault share of past payments, in basis points of one",
              "accepted-token atom, paid with the next settlement."
            ],
            "type": "u16"
          }
        ]
      }
    },
    {
      "name": "referralAccrual",
      "docs": [
        "Claimable referral revenue for one partner, market, and debt asset."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "referralPartner",
            "type": "pubkey"
          },
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "assetMint",
            "type": "pubkey"
          },
          {
            "name": "amount",
            "type": "u64"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "pendingCommission",
            "type": {
              "defined": {
                "name": "referralCommissionCarry"
              }
            }
          }
        ]
      }
    },
    {
      "name": "referralCommissionCarry",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "wholeAtoms",
            "type": "u128"
          },
          {
            "name": "fractionalUnits",
            "docs": [
              "Sub-atom numerator with denominator 10,000 times 2^64."
            ],
            "type": "u128"
          }
        ]
      }
    },
    {
      "name": "referralDebtBasis",
      "docs": [
        "The accrued protocol component of one position's debt shares. The extra",
        "numerator units preserve earlier accrual exactly when new shares dilute it."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "indexQ64",
            "type": "u128"
          },
          {
            "name": "extra",
            "type": "u128"
          }
        ]
      }
    },
    {
      "name": "referralPartner",
      "docs": [
        "A permissioned, protocol-wide referral registry entry."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "authority",
            "type": "pubkey"
          },
          {
            "name": "recipient",
            "type": "pubkey"
          },
          {
            "name": "interestShareBps",
            "type": "u16"
          },
          {
            "name": "active",
            "type": "bool"
          },
          {
            "name": "bump",
            "type": "u8"
          }
        ]
      }
    },
    {
      "name": "reserveShares",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "srlpSupply",
            "type": "u64"
          },
          {
            "name": "forfeitedSrlpSupply",
            "docs": [
              "srLP units burned directly through Token-2022 instead of through",
              "`remove_liquidity`. Their principal is forfeited and stays in",
              "`srlp_supply`, like `MIN_LIQUIDITY`, but they are excluded from the",
              "swap-fee and interest denominators so no new yield accrues to them."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "reserves",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "flashReceivable",
            "docs": [
              "Same-transaction collateral receivable. Included in backing, excluded",
              "from cash available to swaps, loans and withdrawals."
            ],
            "type": "u64"
          },
          {
            "name": "liveReserve",
            "docs": [
              "Wider than SPL custody: includes cash, indexed public debt and synthetic",
              "hLP backing. Unpaid interest never becomes executable curve inventory."
            ],
            "type": "u128"
          },
          {
            "name": "cashReserve",
            "type": "u64"
          },
          {
            "name": "baseHlpBackingInventory",
            "docs": [
              "Physical reserve-vault atoms removed from executable AMM inventory by",
              "base-hLP deleveraging. They are conservation-only bookkeeping, excluded",
              "from hLP NAV and exit output, and return to executable cash pro rata as",
              "base hLP exits."
            ],
            "type": "u64"
          },
          {
            "name": "quoteHlpBackingInventory",
            "docs": [
              "Quote-hLP counterpart of `base_hlp_backing_inventory`; never a second",
              "hLP NAV or withdrawal claim."
            ],
            "type": "u64"
          },
          {
            "name": "protectedRecenterReserve",
            "docs": [
              "Physical reserve-vault atoms retained from toxicity surcharge for a",
              "future protected recenter. They are custody-backed but excluded from",
              "executable cash/live reserves, srLP NAV, and every withdrawal claim."
            ],
            "type": "u64"
          },
          {
            "name": "parkedPayoutLiability",
            "docs": [
              "Reserve-vault atoms owed to leverage positions from closes and",
              "decreases the outflow breaker could not pay at once: the sum of their",
              "`parked_payout`. Custody-backed, outside cash and live reserves, and",
              "paid out only by `withdraw_parked_payout`."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "revenueRecipients",
      "docs": [
        "Protocol revenue wallets, as in v1. Each auction lane pays its wallet as",
        "the lane treasury. Recipient token accounts are validated",
        "against these owners."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "futarchyTreasury",
            "docs": [
              "Treasury of the fee auction lane; also receives delegated leverage-close fees."
            ],
            "type": "pubkey"
          },
          {
            "name": "buybacksVault",
            "docs": [
              "Treasury of the buyback auction lane."
            ],
            "type": "pubkey"
          },
          {
            "name": "teamTreasury",
            "docs": [
              "Receives the market creation fee."
            ],
            "type": "pubkey"
          }
        ]
      }
    },
    {
      "name": "revenueShare",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "swapBps",
            "type": "u16"
          },
          {
            "name": "interestBps",
            "docs": [
              "Global markup added to base borrowing interest. Each market closes",
              "elapsed interest at its previous value before binding a changed markup."
            ],
            "type": "u16"
          }
        ]
      }
    },
    {
      "name": "risk",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "basePriceEmaE18",
            "type": "u128"
          },
          {
            "name": "quotePriceEmaE18",
            "type": "u128"
          },
          {
            "name": "directionalBasePriceEmaE18",
            "type": "u128"
          },
          {
            "name": "directionalQuotePriceEmaE18",
            "type": "u128"
          },
          {
            "name": "basePriceEmaRemainderNad",
            "docs": [
              "Signed remainders of the four price EMAs above, each the nearest whole",
              "unit, in billionths of a unit within [-NAD/2, NAD/2)."
            ],
            "type": "i32"
          },
          {
            "name": "quotePriceEmaRemainderNad",
            "type": "i32"
          },
          {
            "name": "directionalBasePriceEmaRemainderNad",
            "type": "i32"
          },
          {
            "name": "directionalQuotePriceEmaRemainderNad",
            "type": "i32"
          },
          {
            "name": "cachedSpotBasePriceE18",
            "type": "u128"
          },
          {
            "name": "cachedSpotQuotePriceE18",
            "type": "u128"
          },
          {
            "name": "observedCurveDepthNad",
            "docs": [
              "Last observed total active curve depth in market amount units (see Market)."
            ],
            "type": "u128"
          },
          {
            "name": "curveDepthEmaNad",
            "docs": [
              "EMA of total active curve depth in market amount units (see Market)."
            ],
            "type": "u128"
          },
          {
            "name": "admissionCurveDepthNad",
            "docs": [
              "One-way depth for admitting new debt: it falls at once to the lowest",
              "observed depth and recovers with the longer of the depth EMA's half-life",
              "and six hours, so depth added and removed around a borrow cannot",
              "underwrite it. Zero before the first observation."
            ],
            "type": "u128"
          },
          {
            "name": "lastSnapshotSlot",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "riskRateConfig",
      "docs": [
        "Coverage-and-utilization controller configuration. Initial APR is creation-only."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "lowerSignalNad",
            "type": "u64"
          },
          {
            "name": "upperSignalNad",
            "type": "u64"
          },
          {
            "name": "lowerUtilizationBps",
            "type": "u16"
          },
          {
            "name": "upperUtilizationBps",
            "type": "u16"
          },
          {
            "name": "halfLifeMs",
            "type": "u64"
          },
          {
            "name": "initialAprNad",
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "runtimePricing",
      "type": {
        "kind": "struct",
        "fields": []
      }
    },
    {
      "name": "trancheCapital",
      "docs": [
        "Junior's portion of the AMM's existing reserve shares. Senior receipts stay",
        "one-for-one with the remaining reserve shares, including hLP-held receipts.",
        "Junior receipts have their own exchange rate after income, losses and fees."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "juniorReserveShares",
            "type": "u64"
          },
          {
            "name": "juniorReceiptSupply",
            "type": "u64"
          },
          {
            "name": "permanentReceipts",
            "docs": [
              "Funded, nonredeemable protocol receipts; included in junior supply."
            ],
            "type": "u64"
          },
          {
            "name": "queuedReceipts",
            "docs": [
              "Escrow remains junior until a successful conversion or cancellation."
            ],
            "type": "u64"
          },
          {
            "name": "generation",
            "type": "u64"
          },
          {
            "name": "overburnedLossValue",
            "docs": [
              "Value, in the shared market numeraire, by which earlier rounded-up",
              "loss burns exceeded the losses they covered. It offsets later losses",
              "so partitioning one loss into many events cannot over-burn junior."
            ],
            "type": "u128"
          },
          {
            "name": "reserved",
            "docs": [
              "Where the compounding carry was. Nothing reads it; it is written as",
              "zero."
            ],
            "type": "u64"
          },
          {
            "name": "restrictedSlots",
            "docs": [
              "Slots, summed over closed intervals, during which a pending hLP loss",
              "restricted queued junior exits. Junior exit conversion is",
              "blocked then, and a ticket's exercise window does not run."
            ],
            "type": "u64"
          },
          {
            "name": "restrictedSince",
            "docs": [
              "One plus the slot at which the current restriction began; zero when",
              "no restriction is active."
            ],
            "type": "u64"
          },
          {
            "name": "openingReceiptPadding",
            "docs": [
              "Unfunded portion of the opening 1,000 receipts, used to normalize the archive threshold."
            ],
            "type": "u16"
          }
        ]
      }
    },
    {
      "name": "trancheIncome",
      "docs": [
        "Custody-backed junior income. Cached ownership is synchronized by every",
        "capital transition; the market invariant checks it against the shared book."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "initialized",
            "type": "bool"
          },
          {
            "name": "incomeShareBps",
            "type": "u16"
          },
          {
            "name": "reserveShares",
            "type": "u64"
          },
          {
            "name": "receiptSupply",
            "type": "u64"
          },
          {
            "name": "swapGrowthQ64",
            "type": "u128"
          },
          {
            "name": "interestGrowthQ64",
            "type": "u128"
          },
          {
            "name": "swapRemainder",
            "type": "u64"
          },
          {
            "name": "interestRemainder",
            "type": "u64"
          },
          {
            "name": "seedSwapAmount",
            "type": "u64"
          },
          {
            "name": "seedInterestAmount",
            "type": "u128"
          },
          {
            "name": "seedSwapCheckpoint",
            "type": "u128"
          },
          {
            "name": "seedInterestCheckpoint",
            "type": "u128"
          },
          {
            "name": "seedSwapRemainder",
            "type": "u64"
          },
          {
            "name": "seedInterestRemainder",
            "type": "u64"
          },
          {
            "name": "carry",
            "type": {
              "defined": {
                "name": "trancheRevenueCarry"
              }
            }
          }
        ]
      }
    },
    {
      "name": "tranchePolicy",
      "docs": [
        "Operator-configured junior income allocation. Exit timing and the request and",
        "liquidation fees remain fixed by the protocol."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "juniorIncomeShareBps",
            "type": "u16"
          }
        ]
      }
    },
    {
      "name": "trancheRevenueCarry",
      "docs": [
        "Carry sub-basis-point atoms across credits so splitting a payment into many",
        "small transfers cannot change either tranche's governed allocation."
      ],
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "interestRemainderBps",
            "type": "u16"
          },
          {
            "name": "swapRemainderBps",
            "type": "u16"
          }
        ]
      }
    },
    {
      "name": "updateLeverageOrderArgs",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "orderId",
            "type": "u64"
          },
          {
            "name": "kind",
            "type": "u8"
          },
          {
            "name": "triggerPriceE18",
            "docs": [
              "Symmetric EMA threshold in whole debt tokens per collateral token, at Dusk's `PRICE_SCALE`."
            ],
            "type": "u128"
          },
          {
            "name": "closeBps",
            "type": "u16"
          },
          {
            "name": "minOwnerPayout",
            "docs": [
              "Positive minimum owner credit in debt-token atoms after debt and all fees."
            ],
            "type": "u64"
          }
        ]
      }
    },
    {
      "name": "yieldAccount",
      "type": {
        "kind": "struct",
        "fields": [
          {
            "name": "owner",
            "type": "pubkey"
          },
          {
            "name": "market",
            "type": "pubkey"
          },
          {
            "name": "lpMint",
            "docs": [
              "LP mint whose balance earns this account's revenue stream. This keeps",
              "base-hLP, quote-hLP, and srLP entitlements in disjoint PDA namespaces."
            ],
            "type": "pubkey"
          },
          {
            "name": "assetMint",
            "type": "pubkey"
          },
          {
            "name": "tokenKind",
            "type": "u8"
          },
          {
            "name": "recipient",
            "type": "pubkey"
          },
          {
            "name": "swapFeeCheckpointQ64",
            "type": "u128"
          },
          {
            "name": "interestCheckpointQ64",
            "type": "u128"
          },
          {
            "name": "accruedSwapFeeAmount",
            "docs": [
              "Bounded by the market's u64 swap-fee liability."
            ],
            "type": "u64"
          },
          {
            "name": "accruedInterestAmount",
            "docs": [
              "Credited interest is tracked in u128 market-wide, so a holder that",
              "stays uncheckpointed can accrue more than u64::MAX atoms. Harvest pays",
              "it in u64-sized slices."
            ],
            "type": "u128"
          },
          {
            "name": "swapFeeRemainderQ64",
            "docs": [
              "Sub-token fixed-point entitlement carried across checkpoints. Keeping",
              "this remainder prevents transfer/checkpoint frequency from destroying",
              "holder yield through repeated flooring."
            ],
            "type": "u64"
          },
          {
            "name": "interestRemainderQ64",
            "type": "u64"
          },
          {
            "name": "bump",
            "type": "u8"
          },
          {
            "name": "harvestAuthority",
            "docs": [
              "Optional caller allowed to harvest to the recipient without controlling",
              "the LP or changing either yield permission. Only the owner may set it."
            ],
            "type": {
              "option": "pubkey"
            }
          },
          {
            "name": "escrowBalance",
            "docs": [
              "Owner's junior exit escrow receipts. They keep earning junior interest",
              "and are checkpointed alongside the liquid balance."
            ],
            "type": "u64"
          }
        ]
      }
    }
  ]
};
