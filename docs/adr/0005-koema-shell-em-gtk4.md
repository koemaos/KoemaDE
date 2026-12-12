# 0005: O Koema Shell usa GTK4 via gtk4-rs

Data: 2026-11-23
Status: aceita

## Contexto

O Koema Shell precisa de `layer-shell`, de um motor de temas CSS (ADR 0004) e de uma janela de configurações animada. O projeto original pedia que tudo fosse reescrito em Rust. As alternativas eram iced (Rust puro, sem CSS) e Qt via `cxx-qt` (mais próximo do YASB original, ponte com Rust menos madura).

## Decisão

O Koema Shell é escrito em Rust com `gtk4-rs` e `gtk4-layer-shell`. "Em Rust" refere-se ao código do Koema, não às bibliotecas de que ele depende.

## Por quê

O GTK4 é a única opção que entrega um motor de CSS pronto e maduro, com recarga de tema em tempo de execução e boa integração em Rust. Com iced, o motor de CSS teria de ser escrito antes da primeira Ilha.

## Custo aceito

O Shell depende de uma biblioteca em C. Os temas do YASB, escritos para o Qt, precisam de conversão para o CSS do GTK.
