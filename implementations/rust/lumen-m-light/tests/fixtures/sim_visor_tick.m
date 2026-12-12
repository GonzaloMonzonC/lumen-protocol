; ═══════════════════════════════════════════════════════════════
; ECOS·SIM — TICK de simulación social (1 ejecución = 1 tick)
; El JS llama este programa una vez por frame con el estado en
; globals (^POBLACION, ^MUNDO, ^KARMA, ^NORMAS) persistente.
; ═══════════════════════════════════════════════════════════════
S t=$G(^MUNDO("tick"))+1
; ── SEMILLA: sin esto cada corrida es distinta y no hay replay ──
; $ZSEED fija el RNG del motor en el primer tick. La semilla vive en
; ^MUNDO("seed") para que todos los ticks de una corrida usen la misma
; secuencia y se pueda repetir la película exactamente.
I t=1 S ^MUNDO("seed")=$G(^MUNDO("seed"),42)
I t=1 S x=$ZSEED(^MUNDO("seed"))
S ^MUNDO("tick")=t

; ── evento inyectado por el visor (botón ⛈/🌾) ──
I $G(^MUNDO("inyecta"))'="" S ^MUNDO("evento")=^MUNDO("inyecta"),^MUNDO("inyecta")=""

; ── comida crece (homeostasis, máx 12) ──
S ^MUNDO("comida")=$G(^MUNDO("comida"))+2
I ^MUNDO("comida")>12 S ^MUNDO("comida")=12

; ── evento natural cada 5 ticks ──
I t#5=0 D
. S ev=$R(3)
. I ev=0 S ^MUNDO("evento")="tormenta"
. E  I ev=1 S ^MUNDO("evento")="fertilidad"
. E  S ^MUNDO("evento")="calma"

; ── metabolismo + envejecimiento + movimiento ──
S n=""
F  S n=$O(^POBLACION(n)) Q:n=""  D
. I n="__n" Q
. S e=$G(^POBLACION(n,"energia"))
. I e<=0 K ^POBLACION(n) Q
. ; coste base + evento
. S coste=1
. I ^MUNDO("evento")="tormenta" S coste=coste+2
. S e=e-coste
. I ^MUNDO("evento")="fertilidad" S e=e+1
. ; genes pasivos
. S g=$G(^POBLACION(n,"genes"))
. I g["fuerte" S e=e+1
. I g["astuto" S e=e+1
. I g["rapido" S e=e+1
. S ^POBLACION(n,"energia")=e
. S ^POBLACION(n,"edad")=$G(^POBLACION(n,"edad"))+1
. ; muerte por vejez (edad>20 y energía<10)
. I ^POBLACION(n,"edad")>20,^POBLACION(n,"energia")<10 K ^POBLACION(n) Q
. ; movimiento: atracción a la comida + ruido browniano
. S dx=50-^POBLACION(n,"x")
. S dy=50-^POBLACION(n,"y")
. S ^POBLACION(n,"x")=$G(^POBLACION(n,"x"),50)+(dx/25)+($R(7)-3)
. S ^POBLACION(n,"y")=$G(^POBLACION(n,"y"),50)+(dy/25)+($R(7)-3)
. I ^POBLACION(n,"x")<0 S ^POBLACION(n,"x")=0
. I ^POBLACION(n,"x")>100 S ^POBLACION(n,"x")=100
. I ^POBLACION(n,"y")<0 S ^POBLACION(n,"y")=0
. I ^POBLACION(n,"y")>100 S ^POBLACION(n,"y")=100
. ; reproducción si excedente
. I e>25 D
. . S ^POBLACION("__n")=^POBLACION("__n")+1
. . S hijo="H"_^POBLACION("__n")
. . S ^POBLACION(hijo,"energia")=(e\2)
. . S ^POBLACION(hijo,"edad")=0
. . S ^POBLACION(hijo,"padre")=n
. . S ^POBLACION(hijo,"x")=$G(^POBLACION(n,"x"))+($R(11)-5)
. . S ^POBLACION(hijo,"y")=$G(^POBLACION(n,"y"))+($R(11)-5)
. . I ^POBLACION(hijo,"x")<0 S ^POBLACION(hijo,"x")=0
. . I ^POBLACION(hijo,"x")>100 S ^POBLACION(hijo,"x")=100
. . I ^POBLACION(hijo,"y")<0 S ^POBLACION(hijo,"y")=0
. . I ^POBLACION(hijo,"y")>100 S ^POBLACION(hijo,"y")=100
. . ; mutación de genes
. . S padre_genes=$G(^POBLACION(n,"genes"))
. . S mut=$R(4)
. . I mut=0 S ^POBLACION(hijo,"genes")="fuerte|cazador"
. . E  I mut=1 S ^POBLACION(hijo,"genes")="rapido|herborista"
. . E  I mut=2 S ^POBLACION(hijo,"genes")="astuto|social"
. . E  S ^POBLACION(hijo,"genes")=padre_genes
. . S e=(e\2)
. . S ^POBLACION(n,"energia")=e
. . S ^MUNDO("ultimo_evento")="nacimiento:"_hijo

; ── colisión social cada 3 ticks → LLM → karma → norma ──
I t#3=0 D
. ; candidato = el más hambriento
. S cand="",min=999999
. S n=""
. F  S n=$O(^POBLACION(n)) Q:n=""  D
. . I n="__n" Q
. . S e=$G(^POBLACION(n,"energia"))
. . I e<min S min=e,cand=n
. ; rival = el primer otro organismo
. S rival=""
. S n=""
. F  S n=$O(^POBLACION(n)) Q:n=""  D
. . I n="__n" Q
. . I n'=cand S rival=n Q
. I rival="" Q
. ; ¿norma vigente? → heurística SIN LLM (caché de decisiones)
. S norma=$G(^NORMAS("reparto"))
. I norma'="" D
. . I norma["menos energia" D
. . . S ^POBLACION(cand,"estrategia")="cede por norma"
. . . S ^KARMA(cand,"cedio")=$G(^KARMA(cand,"cedio"))+1
. . . S ^KARMA(rival,"gano")=$G(^KARMA(rival,"gano"))+1
. . . S ^POBLACION(rival,"energia")=$G(^POBLACION(rival,"energia"))+3
. . . S ^MUNDO("ultima_colision")=cand_"|"_rival_"|cede:"_cand
. . E  D
. . . S ^POBLACION(cand,"estrategia")="compite por norma"
. . . S ^KARMA(cand,"gano")=$G(^KARMA(cand,"gano"))+1
. . . S ^KARMA(rival,"cedio")=$G(^KARMA(rival,"cedio"))+1
. . . S ^POBLACION(cand,"energia")=$G(^POBLACION(cand,"energia"))+3
. . . S ^MUNDO("ultima_colision")=cand_"|"_rival_"|compite:"_cand
. . S ^MUNDO("colisiones")=$G(^MUNDO("colisiones"))+1
. . Q
. ; sin norma → el LLM decide (muestreo por saliencia)
. S prompt="Eres "_cand_" (energia "_min_") y te cruzas con "_rival_" (energia "_$G(^POBLACION(rival,"energia"))_"). Hay "_^MUNDO("comida")_" de comida y el mundo esta en "_^MUNDO("evento")_". Elige UNA accion: ceder, competir, buscar_comida o descansar. Responde SOLO la palabra."
. S res=$DEVICE("llm:call",prompt)
. S ^POBLACION(cand,"estrategia")=res
. S ^MUNDO("ultimo_pensamiento")=cand
. I $F(res,"ceder")>0 D
. . S ^KARMA(cand,"cedio")=$G(^KARMA(cand,"cedio"))+1
. . S ^KARMA(rival,"gano")=$G(^KARMA(rival,"gano"))+1
. . S ^POBLACION(rival,"energia")=$G(^POBLACION(rival,"energia"))+3
. . S ^MUNDO("ultima_colision")=cand_"|"_rival_"|cede:"_cand
. E  I $F(res,"competir")>0 D
. . S ^KARMA(cand,"gano")=$G(^KARMA(cand,"gano"))+1
. . S ^KARMA(rival,"cedio")=$G(^KARMA(rival,"cedio"))+1
. . S ^POBLACION(cand,"energia")=$G(^POBLACION(cand,"energia"))+3
. . S ^MUNDO("ultima_colision")=cand_"|"_rival_"|compite:"_cand
. E  I $F(res,"buscar")>0 D
. . S ^POBLACION(cand,"energia")=$G(^POBLACION(cand,"energia"))+2
. . S ^MUNDO("comida")=^MUNDO("comida")-1
. . I ^MUNDO("comida")<0 S ^MUNDO("comida")=0
. . S ^MUNDO("ultima_colision")=cand_"|"_rival_"|busca:"_cand
. E  D
. . S ^POBLACION(cand,"energia")=$G(^POBLACION(cand,"energia"))+1
. . S ^MUNDO("ultima_colision")=cand_"|"_rival_"|descansa:"_cand
. S ^MUNDO("colisiones")=$G(^MUNDO("colisiones"))+1
. ; cada 4 colisiones → LLM GRUPAL → norma cacheable
. I ^MUNDO("colisiones")#4=0 D
. . S cg=""
. . S n=""
. . F  S n=$O(^KARMA(n)) Q:n=""  D
. . . S cg=cg_n_":g"_$G(^KARMA(n,"gano"))_"c"_$G(^KARMA(n,"cedio"))_" "
. . S gprompt="Karma del grupo: "_cg_". Dicta UNA norma de reparto justa en menos de 12 palabras, empezando por: 'Cede el que tenga' o 'Compite el que tenga'."
. . S gres=$DEVICE("llm:call",gprompt)
. . S ^NORMAS("reparto")=gres
. . S ^MUNDO("ultima_norma")=gres
. . S ^MUNDO("ultimo_pensamiento")="grupo"
Q
