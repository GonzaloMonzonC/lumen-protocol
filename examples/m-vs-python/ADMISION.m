; Motor de admision — M (M-Light).
;
; Datos: ^CASO(id,campo)  Salida: ^DEC(id,campo)  Agregado: ^AGG(tipo,clave)
; Uso: S ^PARAM("n")=<n> D MAIN^ADMISION
;
; NOTA M-Light: el operador NOT clasico (') no evalua como en MUMPS; se usan
; comparaciones explicitas (<= / >=). Y `G <etiqueta>` no sale bien desde el
; cuerpo de una rutina: las reglas se encadenan con `I reg="sin_regla"`.

MAIN
 N n,i
 S n=^PARAM("n")
 K ^CASO,^DEC,^AGG,^RES
 F I=0:1:n-1 D
 . S ^CASO(I,"edad")=18+(I*7#60)
 . S ^CASO(I,"ingresos")=500+(I*137#6000)
 . S ^CASO(I,"deuda")=(I*313#8000)
 . S ^CASO(I,"dependientes")=(I*3#7)
 . S ^CASO(I,"alertas")=(I*5#3)
 F I=0:1:n-1 D
 . D DECIDE(I)
 S ^RES("n")=n
 S ^RES("huella")=$$HUELLA(n)
 D RESUMEN
 Q

DECIDE(id)
 S edad=^CASO(id,"edad"),ing=^CASO(id,"ingresos"),deu=^CASO(id,"deuda")
 S dep=^CASO(id,"dependientes"),ale=^CASO(id,"alertas")
 S ratio=deu/ing
 I ing<=0 S ratio=999
 S cap=ing-(deu/12)-(dep*150)
 S punt=100
 S punt=punt-((ratio*100)\1)
 ; tope de +30 por ingresos (igual que min(ingresos/100, 30) del Python)
 S inc=(ing/100)\1
 I inc>30 S inc=30
 S punt=punt+inc
 I punt>130 S punt=130
 S punt=punt-(dep*5)-(ale*20)
 S punt=punt-10
 I edad>=25 I edad<=65 S punt=punt+20
 I punt<0 S punt=0
 I punt>100 S punt=100
 ;
 S reg="sin_regla",res=3
 I edad<18 S reg="menor_de_edad",res=2
 I reg="sin_regla" I ing<=0 S reg="sin_ingresos",res=2
 I reg="sin_regla" I ale>=2 S reg="alerta_fraude",res=2
 I reg="sin_regla" I ratio>0.65 S reg="endeudamiento_critico",res=2
 I reg="sin_regla" I cap<0 S reg="capacidad_negativa",res=2
 I reg="sin_regla" I edad>70 S reg="edad_jubilacion",res=3
 I reg="sin_regla" I dep>5 S reg="dependientes_excesivos",res=3
 I reg="sin_regla" I ratio>0.45 S reg="endeudamiento_alto",res=3
 I reg="sin_regla" I ale=1 S reg="alerta_menor",res=3
 I reg="sin_regla" I punt<30 S reg="puntuacion_baja",res=3
 I reg="sin_regla" I punt<60 S reg="puntuacion_media",res=3
 I reg="sin_regla" I ing>5000 S reg="ingresos_altos",res=1
 I reg="sin_regla" I ratio<0.20 S reg="endeudamiento_bajo",res=1
 I reg="sin_regla" I punt>=85 S reg="puntuacion_alta",res=1
 I reg="sin_regla" I deu=0 S reg="sin_historial",res=1
 S ^DEC(id,"resultado")=res,^DEC(id,"regla")=reg,^DEC(id,"puntuacion")=punt
 Q res

HUELLA(n)
 N i,h
 S h=0
 F i=0:1:n-1 S h=h+(^DEC(i,"puntuacion")*(i+1))
 Q h

RESUMEN
 N i,r,k
 F i=0:1:^RES("n")-1 D
 . S r=^DEC(i,"resultado")
 . S ^AGG("resultado",r)=$G(^AGG("resultado",r))+1
 . S k=^DEC(i,"regla")
 . S ^AGG("regla",k)=$G(^AGG("regla",k))+1
 Q
